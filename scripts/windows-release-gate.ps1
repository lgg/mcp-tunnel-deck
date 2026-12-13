# Windows PowerShell 5.1 compatible. Works on GitHub-hosted Windows x64.
param([Parameter(Mandatory=$true)][ValidateSet('Preflight','Prepare','Build','Package','Smoke','Cleanup')][string]$Phase)
$ErrorActionPreference='Stop'
function Require-Native([string]$Operation) {
    if ($LASTEXITCODE -ne 0) { throw "$Operation failed (exit $LASTEXITCODE)" }
}
function Export-Env([string]$Name,[string]$Value) {
    [IO.File]::AppendAllText($env:GITHUB_ENV,("$Name=$Value"+[Environment]::NewLine),[Text.UTF8Encoding]::new($false))
}
function Write-Json([string]$Path,$Value) {
    [IO.File]::WriteAllText($Path,($Value | ConvertTo-Json -Depth 10 -Compress),[Text.UTF8Encoding]::new($false))
}
function App-Binary {
    Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc/release/mcp-tunnel-deck.exe'
}
function Safe-PrivateAcl {
    $user=[Security.Principal.WindowsIdentity]::GetCurrent().User
    $system=[Security.Principal.SecurityIdentifier]::new('S-1-5-18')
    $acl=[Security.AccessControl.DirectorySecurity]::new()
    $acl.SetAccessRuleProtection($true,$false)
    $acl.SetOwner($user)
    foreach ($sid in @($user,$system)) {
        $rule=[Security.AccessControl.FileSystemAccessRule]::new($sid,[Security.AccessControl.FileSystemRights]::FullControl,[Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit',[Security.AccessControl.PropagationFlags]::None,[Security.AccessControl.AccessControlType]::Allow)
        $acl.AddAccessRule($rule)
    }
    $acl
}
function Ensure-PrivateDirectory([string]$Path,$Acl) {
    if (!(Test-Path -LiteralPath $Path)) { [IO.Directory]::CreateDirectory($Path,$Acl) | Out-Null }
    $item=Get-Item -LiteralPath $Path -Force
    if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Unsafe CI directory' }
    $owner=[IO.Directory]::GetAccessControl($Path).GetOwner([Security.Principal.SecurityIdentifier])
    $me=[Security.Principal.WindowsIdentity]::GetCurrent().User
    if ($owner.Value -ne $me.Value) { throw 'CI directory must belong to this runner user' }
    [IO.Directory]::SetAccessControl($Path,$Acl)
}
switch ($Phase) {
    'Preflight' {
        # Parse every release script before allocating build directories.
        foreach ($script in @('windows-release-gate.ps1','publish-windows-release.ps1','windows-update-smoke.ps1','prune-integrated-branches.ps1')) {
            $tokens=$null; $errors=$null
            $null=[Management.Automation.Language.Parser]::ParseFile((Join-Path $PSScriptRoot $script),[ref]$tokens,[ref]$errors)
            if ($errors.Count -gt 0) { $errors | ForEach-Object { Write-Host $_.Message }; throw "PowerShell syntax error in $script" }
        }
        if ($env:GITHUB_REPOSITORY -ne 'lgg/mcp-tunnel-deck') { throw 'Invalid release repository' }
        $visual=$env:GITHUB_REF_NAME -eq 'feature/visual-polish-50'
        if ($visual) { $tag=$env:RELEASE_TAG; if ($tag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') { throw 'Invalid planned release version' } }
        elseif ($env:GITHUB_REF_NAME -match '^release/(v[0-9]+\.[0-9]+\.[0-9]+)$') { $tag=$Matches[1] }
        else { throw 'Invalid versioned release context' }
        if ([Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) { throw 'GUI smoke requires an interactive desktop; the runner is in session 0' }
        $cargoBin=Join-Path $env:USERPROFILE '.cargo/bin'
        if (Test-Path -LiteralPath (Join-Path $cargoBin 'cargo.exe')) {
            $env:PATH="$cargoBin;$env:PATH"
            [IO.File]::AppendAllText($env:GITHUB_PATH,($cargoBin+[Environment]::NewLine),[Text.UTF8Encoding]::new($false))
        }
        if (!(Get-Command cargo -ErrorAction SilentlyContinue) -or !(Get-Command rustc -ErrorAction SilentlyContinue)) { throw 'Rust/Cargo not found; install the x64 MSVC Rust toolchain for the runner user' }
        $rust=rustc -vV; Require-Native 'rustc version'
        if (!($rust -match '^host: x86_64-pc-windows-msvc$')) { throw 'x64 MSVC Rust toolchain required' }
        $rust
        $meta=cargo metadata --locked --format-version 1 --no-deps; Require-Native 'Cargo metadata'
        $pkg=($meta | ConvertFrom-Json).packages | Where-Object { $_.name -eq 'mcp-tunnel-deck' }
        if ("v$($pkg.version)" -ne $tag) { throw 'Branch version does not match Cargo package' }
        $current=(& git rev-parse HEAD); Require-Native 'Verify checkout'
        if ($current -ne $env:GITHUB_SHA) { throw 'Wrong checkout' }
        $api="$env:GITHUB_API_URL/repos/$env:GITHUB_REPOSITORY"
        $headers=@{Authorization="Bearer $env:GH_TOKEN";Accept='application/vnd.github+json';'X-GitHub-Api-Version'='2022-11-28'}
        $query=[Uri]::EscapeDataString("lgg:$env:GITHUB_REF_NAME")
        $response=Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "$api/pulls?state=open&base=master&head=$query"
        $prs=@($response)
        if ($prs.Count -ne 1) { throw 'Expected one open release PR' }
        if ($prs[0].draft -or $prs[0].head.repo.full_name -ne $env:GITHUB_REPOSITORY -or ($visual -and $prs[0].number -ne 51)) { throw 'Release requires a ready same-repository PR' }
        if ($prs[0].head.sha -ne $env:GITHUB_SHA) {
            & git fetch --no-tags origin ($prs[0].head.sha); Require-Native 'Fetch current PR head'
            & node scripts/release-reuse.cjs same $env:GITHUB_SHA ($prs[0].head.sha); Require-Native 'Verify unchanged functional inputs'
        }
        try {
            $existing=Invoke-RestMethod -UseBasicParsing -Headers $headers -Uri "$api/releases/tags/$tag"
        } catch {
            if (!$_.Exception.Response -or [int]$_.Exception.Response.StatusCode -ne 404) { throw }
            $existing=$null
        }
        if ($existing -and !$existing.draft) { throw 'Release already published; do not rebuild' }
        Export-Env RELEASE_TAG $tag
        Export-Env RELEASE_PR ([string]$prs[0].number)
    }
    'Prepare' {
        $private=Join-Path $env:LOCALAPPDATA ('TunnelDeck-CI-'+[Guid]::NewGuid().ToString('N'))
        $target=Join-Path $env:LOCALAPPDATA 'TunnelDeck-CI-CargoTarget'
        $acl=Safe-PrivateAcl
        Ensure-PrivateDirectory $private $acl
        Export-Env CI_FIXTURE_ROOT $private
        Ensure-PrivateDirectory $target $acl
        Export-Env CARGO_TARGET_DIR $target
        Export-Env CI_ORIGINAL_TEMP $env:TEMP
        Export-Env CI_ORIGINAL_TMP $env:TMP
        Export-Env TEMP $private
        Export-Env TMP $private
        Export-Env NO_PROXY '127.0.0.1,localhost,::1'
    }
    'Build' {
        if (!$env:CI_FIXTURE_ROOT -or !$env:CARGO_TARGET_DIR) { throw 'CI directories not initialized' }
        # The integration targets require Cargo to compile the normal executable as well.
        # The feature only enables the standalone test peer. No second cargo build.
        node --check frontend/app.js; Require-Native 'Frontend syntax'
        node --check frontend/glass.js; Require-Native 'Optical material syntax'
        node frontend/test.cjs; Require-Native 'Frontend regression tests'
        cargo test --locked --target x86_64-pc-windows-msvc --release --all-targets --features test-fixtures
        Require-Native 'Cargo build and tests'
        if (!(Test-Path -LiteralPath (App-Binary) -PathType Leaf)) { throw 'Cargo did not produce the application executable' }
    }
    'Package' {
        New-Item -ItemType Directory -Path dist/portable,dist/out -Force | Out-Null
        Copy-Item -LiteralPath (App-Binary) -Destination dist/portable/TunnelDeck.exe
        Copy-Item README.md,README.ru.md,CHANGELOG.md dist/portable/
        Copy-Item -Recurse locales,adapters,docs,catalog,assets dist/portable/
        $name="TunnelDeck-$env:RELEASE_TAG-windows-x64.zip"
        $zip="dist/out/$name"
        Compress-Archive -Path dist/portable/* -DestinationPath $zip
        $hash=(Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant()
        "$hash  $name" | Set-Content -Encoding ascii "$zip.sha256"
        & git diff --exit-code -- Cargo.lock; Require-Native 'Dependency lockfile check'
        $manifest=@{schema=1;sha=$env:GITHUB_SHA;tag=$env:RELEASE_TAG;pr=[int]$env:RELEASE_PR;archive=$name;digest=$hash;lock=(Get-FileHash Cargo.lock -Algorithm SHA256).Hash.ToLowerInvariant()}
        Write-Json (Join-Path (Resolve-Path dist/out).Path 'verified.json') $manifest
    }
    'Smoke' {
        $root=Join-Path $env:CI_FIXTURE_ROOT ('TunnelDeck smoke '+[Guid]::NewGuid().ToString('N'))
        Expand-Archive "dist/out/TunnelDeck-$env:RELEASE_TAG-windows-x64.zip" $root
        $exe=Join-Path $root 'TunnelDeck.exe'
        $check=Start-Process -FilePath $exe -ArgumentList "--self-check $env:RELEASE_TAG" -PassThru
        try {
            if (!$check.WaitForExit(60000)) { throw 'Portable self-check timed out' }
            $check.Refresh()
            if ($check.ExitCode -ne 0) { throw "Portable self-check failed: $($check.ExitCode)" }
        } finally {
            if (!$check.HasExited) { Stop-Process -Id $check.Id -Force }
            $errFile=Join-Path $root 'startup-error.txt'
            if (Test-Path -LiteralPath $errFile) { Get-Content -LiteralPath $errFile }
        }
        $data=Join-Path $root 'data'
        New-Item -ItemType Directory -Path $data -Force | Out-Null
        Write-Json (Join-Path $data 'config.json') @{profiles=@();relay_enabled=$false}
        # Exercise the actual default Tauri/WebView2 runtime without renderer overrides.
        $capturePrevious=$env:TUNNELDECK_CAPTURE_SMOKE
        $env:TUNNELDECK_CAPTURE_SMOKE='1'
        try { $app=Start-Process -FilePath $exe -ArgumentList '--smoke-gui' -PassThru } finally { $env:TUNNELDECK_CAPTURE_SMOKE=$capturePrevious }
        try {
            if (!$app.WaitForExit(90000)) { throw 'GUI smoke timed out before clean exit' }
            $app.Refresh()
            if ($app.ExitCode -ne 0) { throw "GUI smoke failed: $($app.ExitCode)" }
            if (!(Test-Path -LiteralPath (Join-Path $data 'gui-smoke-ok'))) { throw 'Tauri frontend window interaction marker missing' }
            if (!(Test-Path -LiteralPath (Join-Path $data 'gui-smoke-quit'))) { throw 'Tauri frontend Quit action marker missing' }
            foreach ($name in @('layout-smoke-compact.txt','layout-smoke-standard.txt','layout-smoke-mini.txt','layout-smoke-tray-panel.txt','rail-smoke-640.txt','rail-smoke-660.txt','rail-smoke-760.txt','rail-smoke-900.txt','rail-smoke-1000.txt','onboarding-v1')) {
                $marker=Join-Path $data $name
                if (!(Test-Path -LiteralPath $marker -PathType Leaf)) { throw "Required frontend marker missing: $name" }
                Write-Host "$name : $(Get-Content -LiteralPath $marker -Raw)"
            }
            $visualDir=Join-Path $PWD "dist/visual-smoke"
            New-Item -ItemType Directory -Force -Path $visualDir | Out-Null
            Add-Type -AssemblyName System.Drawing
            foreach ($name in @("compact","standard","mini","tray-panel")) {
                $png=Join-Path $data "visual-$name.png"
                if (!(Test-Path -LiteralPath $png -PathType Leaf)) { throw "Required WebView2 screenshot missing: $name" }
                $image=[Drawing.Bitmap]::new($png)
                try {
                    if ($image.Width -lt 100 -or $image.Height -lt 40) { throw "Invalid screenshot dimensions: $name" }
                    $colors=New-Object "System.Collections.Generic.HashSet[int]"
                    for ($y=0;$y -lt $image.Height;$y+=[Math]::Max(1,[int]($image.Height/24))) { for ($x=0;$x -lt $image.Width;$x+=[Math]::Max(1,[int]($image.Width/24))) { $null=$colors.Add($image.GetPixel($x,$y).ToArgb()) } }
                    if ($colors.Count -lt 4) { throw "Blank WebView2 screenshot: $name" }
                    Write-Host "WebView2 screenshot $name : $($image.Width)x$($image.Height)"
                } finally { $image.Dispose() }
                Copy-Item -LiteralPath $png -Destination $visualDir
            }
        } finally {
            if (!$app.HasExited) { Stop-Process -Id $app.Id -Force }
            foreach ($name in @('startup-error.txt','data/native-shell-error.txt','data/native-shell-smoke-phase.txt','data/layout-smoke-error.txt')) {
                $p=Join-Path $root $name
                if (Test-Path -LiteralPath $p) { Write-Host "$name : $(Get-Content -LiteralPath $p -Raw)" }
            }
        }

        # Real packaged GUI launch under a shared-writable executable directory.
        $shared=Join-Path $env:CI_FIXTURE_ROOT ('Shared launch '+[Guid]::NewGuid().ToString('N'))
        $local=Join-Path $env:CI_FIXTURE_ROOT 'local'
        Ensure-PrivateDirectory $local (Safe-PrivateAcl)
        Expand-Archive "dist/out/TunnelDeck-$env:RELEASE_TAG-windows-x64.zip" $shared
        $acl=[IO.Directory]::GetAccessControl($shared)
        $sid=[Security.Principal.SecurityIdentifier]::new('S-1-5-11')
        $rule=[Security.AccessControl.FileSystemAccessRule]::new($sid,[Security.AccessControl.FileSystemRights]::Modify,[Security.AccessControl.InheritanceFlags]'ContainerInherit,ObjectInherit',[Security.AccessControl.PropagationFlags]::None,[Security.AccessControl.AccessControlType]::Allow)
        $acl.AddAccessRule($rule)
        [IO.Directory]::SetAccessControl($shared,$acl)
        $legacy=Join-Path $shared 'data'
        New-Item -ItemType Directory -Path $legacy -Force | Out-Null
        $sentinel=Join-Path $legacy 'config.json'
        [IO.File]::WriteAllText($sentinel,'legacy data must not be loaded or modified')
        $originalHash=(Get-FileHash $sentinel).Hash
        $originalLocal=$env:LOCALAPPDATA
        try {
            $env:LOCALAPPDATA=$local
            for ($attempt=0;$attempt -lt 2;$attempt++) {
                $app=Start-Process -FilePath (Join-Path $shared 'TunnelDeck.exe') -ArgumentList '--smoke-gui' -PassThru
                try {
                    if (!$app.WaitForExit(90000)) { throw 'Shared-parent GUI smoke timed out' }
                    $app.Refresh()
                    if ($app.ExitCode -ne 0) { throw "Shared-parent startup failed: $($app.ExitCode)" }
                    $workspaces=@(Get-ChildItem (Join-Path $local 'TunnelDeck-Data') -Directory)
                    if ($workspaces.Count -ne 1) { throw 'Expected one persistent private workspace' }
                    $data=Join-Path $workspaces[0].FullName 'data'
                    if (!(Test-Path (Join-Path $data 'gui-smoke-ok')) -or !(Test-Path (Join-Path $data 'gui-smoke-quit'))) { throw 'Shared-parent Tauri smoke markers missing' }
                    foreach ($name in @('layout-smoke-compact.txt','layout-smoke-standard.txt','layout-smoke-mini.txt','layout-smoke-tray-panel.txt','rail-smoke-640.txt','rail-smoke-660.txt','rail-smoke-760.txt','rail-smoke-900.txt','rail-smoke-1000.txt','onboarding-v1')) {
                        $marker=Join-Path $data $name
                        if (!(Test-Path -LiteralPath $marker -PathType Leaf)) { throw "Shared-parent frontend marker missing: $name" }
                        Write-Host "Shared $attempt $name : $(Get-Content -LiteralPath $marker -Raw)"
                    }
                    if ($attempt -eq 0) { $first=$data; $configHash=(Get-FileHash (Join-Path $data 'config.json')).Hash }
                    elseif ($first -ne $data -or (Get-FileHash (Join-Path $data 'config.json')).Hash -ne $configHash) { throw 'Fallback data not reused' }
                    Remove-Item (Join-Path $data 'gui-smoke-ok'),(Join-Path $data 'gui-smoke-quit') -Force
                    if ((Get-FileHash $sentinel).Hash -ne $originalHash -or (Test-Path (Join-Path $legacy 'instance.lock'))) { throw 'Untrusted legacy data was modified' }
                } finally {
                    if (!$app.HasExited) { Stop-Process -Id $app.Id -Force }
                    Get-ChildItem (Join-Path $local 'TunnelDeck-Data') -Recurse -ErrorAction SilentlyContinue | Where-Object { $_.Name -in @('startup-error.txt','native-shell-error.txt','layout-smoke-error.txt') } | ForEach-Object { Get-Content -LiteralPath $_.FullName }
                }
            }
            Write-Host 'Shared-parent GUI, private storage reuse and legacy preservation verified'
        } finally { $env:LOCALAPPDATA=$originalLocal }
    }
    'Cleanup' {
        $root=$env:CI_FIXTURE_ROOT
        if ($root -and (Split-Path $root -Parent) -eq $env:LOCALAPPDATA -and (Split-Path $root -Leaf) -match '^TunnelDeck-CI-[0-9a-f]{32}$') {
            if (Test-Path -LiteralPath $root) {
                $item=Get-Item -LiteralPath $root -Force
                if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Refusing redirected fixture cleanup' }
                if ($env:CI_ORIGINAL_TEMP) { $env:TEMP=$env:CI_ORIGINAL_TEMP; Export-Env TEMP $env:TEMP }
                if ($env:CI_ORIGINAL_TMP) { $env:TMP=$env:CI_ORIGINAL_TMP; Export-Env TMP $env:TMP }
                Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
    }
}
