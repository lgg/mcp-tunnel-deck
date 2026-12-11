# Runs only on disposable Windows CI fixture directories; no network, no real user config.
param([Parameter(Mandatory=$true)][string]$Portable)
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path $Portable).Path
if (!$env:CI_FIXTURE_ROOT -or [System.IO.Path]::GetTempPath().TrimEnd([char]92) -ne $env:CI_FIXTURE_ROOT.TrimEnd([char]92)) { throw 'Updater smoke must use the dedicated disposable CI fixture root' }
function Stop-Fixture([string]$Root) {
    $exe = Join-Path $Root 'TunnelDeck.exe'
    Get-Process -Name TunnelDeck -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force -ErrorAction SilentlyContinue
}
function Invoke-Fixture([bool]$Rollback, [bool]$Blocked = $false, [bool]$Hung = $false, [bool]$Invalid = $false) {
    $root = Join-Path ([System.IO.Path]::GetTempPath()) ('TunnelDeck update smoke ' + [Guid]::NewGuid().ToString('N'))
    $data = Join-Path $root 'data'
    $stage = Join-Path $data 'staged/test'
    $null = New-Item -ItemType Directory -Path $stage -Force
    $current = Join-Path $root 'TunnelDeck.exe'
    $next = Join-Path $stage 'TunnelDeck.exe'
    $nonce = [Guid]::NewGuid().ToString('N')
    $helper = Join-Path $data "update-helper-$nonce.exe"
    $proc = $null
    try {
        Copy-Item (Join-Path $source 'TunnelDeck.exe') $current
        Copy-Item $current $helper
        if ($Invalid) { Set-Content -LiteralPath $next -Value "not a PE file" -Encoding ascii }
        elseif ($Rollback) {
            # Valid native PE that fails before readiness, rather than a corrupt executable that may invoke a Windows loader dialog.
            $fixtureSource = Join-Path $data 'failed-start.rs'
            if ($Hung) { $code = 'fn main(){std::thread::sleep(std::time::Duration::from_secs(180));}' }
            else { $code = 'fn main(){std::process::exit(42);}' }
            [IO.File]::WriteAllText($fixtureSource,$code,([System.Text.UTF8Encoding]::new($false)))
            & rustc --edition 2021 --target x86_64-pc-windows-msvc -C opt-level=1 $fixtureSource -o $next
            if ($LASTEXITCODE -ne 0) { throw 'Cannot compile rollback fixture' }
        } else { Copy-Item $current $next }
        $oldDigest = (Get-FileHash -LiteralPath $current -Algorithm SHA256).Hash.ToLowerInvariant()
        $newDigest = (Get-FileHash -LiteralPath $next -Algorithm SHA256).Hash.ToLowerInvariant()
        $config = Join-Path $data 'config.json'
        # A non-autostart managed child proves explicit resume rather than default autostart.
        $fixture = @{profiles=@(@{id='resume-fixture';name='Resume fixture';mode='cmd';shell_command='echo ready>resume-fixture.txt';cwd=$data;auto_start=$false;restart=$false;hide_console=$true});relay_enabled=$false}
        if ($Blocked) { $fixture.ip = @{enabled=$true;allowed=@('203.0.113.1');lookup_url='https://127.0.0.1:1';stop_on_mismatch=$true} }
        [IO.File]::WriteAllText($config,($fixture | ConvertTo-Json -Depth 8 -Compress),([System.Text.UTF8Encoding]::new($false)))
        $configDigest = (Get-FileHash -LiteralPath $config -Algorithm SHA256).Hash.ToLowerInvariant()
        $plan = @{ schema=1; nonce=$nonce; config_digest=$configDigest; target_digest=$newDigest; created=[DateTimeOffset]::UtcNow.ToUnixTimeSeconds(); profiles=@("resume-fixture") }
        [IO.File]::WriteAllText((Join-Path $data 'update-resume.json'),($plan | ConvertTo-Json -Compress),([System.Text.UTF8Encoding]::new($false)))
        Set-Content -LiteralPath (Join-Path $data 'sentinel.txt') -Value 'preserve user data' -Encoding ascii
         $arguments = "--apply-update `"$root`" `"$next`" $newDigest $nonce"
        $proc = Start-Process -FilePath $helper -ArgumentList $arguments -PassThru
        if (!$proc.WaitForExit(100000)) { throw 'Update helper timed out' }
        $proc.Refresh()
        if ($Invalid) {
            if ($proc.ExitCode -eq 0) { throw "Invalid PE accepted" }
            if ((Get-Content (Join-Path $data "update-phase.txt") -Raw).Trim() -ne "invalid-binary") { throw "Invalid PE was not rejected before replacement" }
            if ((Get-FileHash -LiteralPath $current -Algorithm SHA256).Hash.ToLowerInvariant() -ne $oldDigest) { throw "Current binary changed on invalid PE" }
            if (Test-Path (Join-Path $data "update-transaction.json")) { throw "Unexpected transaction after invalid PE rejection" }
            if (!(Test-Path (Join-Path $data "update-resume.json"))) { throw "Missing rejected update intent" }
            if ((Get-FileHash -LiteralPath $config -Algorithm SHA256).Hash.ToLowerInvariant() -ne $configDigest) { throw "Config changed" }
            Write-Host "Verified malformed PE rejection before replacement"
            return
        }
        if ($Rollback) {
            if ($proc.ExitCode -eq 0) { throw 'Failed startup did not trigger rollback' }
            if ((Get-Content (Join-Path $data 'update-phase.txt') -Raw).Trim() -ne 'rolled-back') { throw 'Rollback phase not recorded' }
            if ((Get-FileHash -LiteralPath $current -Algorithm SHA256).Hash.ToLowerInvariant() -ne $oldDigest) { throw 'Rollback hash mismatch' }
            if (!(Test-Path (Join-Path $data 'update-resume.json'))) { throw 'Uncertain resume intent unexpectedly consumed during rollback' }
        } else {
            if ($proc.ExitCode -ne 0) { throw "Verified update failed: $($proc.ExitCode)" }
            if ((Get-Content (Join-Path $data 'update-phase.txt') -Raw).Trim() -ne 'committed') { throw 'Commit phase not recorded' }
            if ((Get-FileHash -LiteralPath $current -Algorithm SHA256).Hash.ToLowerInvariant() -ne $newDigest) { throw 'Installed binary hash mismatch' }
            $deadline = [DateTime]::UtcNow.AddSeconds(15)
            while ((Test-Path (Join-Path $data 'update-resume.json')) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 250 }
            if (Test-Path (Join-Path $data 'update-resume.json')) { throw 'One-shot resume intent was not consumed' }
        }
        if (Test-Path (Join-Path $data 'update-transaction.json')) { throw 'Transaction was not committed or rolled back' }
        if ((Get-FileHash -LiteralPath $config -Algorithm SHA256).Hash.ToLowerInvariant() -ne $configDigest) { throw 'Config was changed' }
        if ((Get-Content -LiteralPath (Join-Path $data 'sentinel.txt') -Raw).Trim() -ne 'preserve user data') { throw 'User data changed' }
        if (!(Get-ChildItem (Join-Path $data 'backups') -Filter 'TunnelDeck-*.exe' | Where-Object { (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant() -eq $oldDigest })) { throw 'Verified backup missing' }
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        do {
            $app = Get-Process -Name TunnelDeck -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $current }
            if ($app) { break }
            Start-Sleep -Milliseconds 250
        } while ([DateTime]::UtcNow -lt $deadline)
        if (!$app) { throw 'Restarted fixture application not running' }
        $resumeMarker = Join-Path $data 'resume-fixture.txt'
        if ($Rollback -or $Blocked) {
            Start-Sleep -Seconds 7
            if (Test-Path $resumeMarker) { throw 'Managed child started during rollback or blocked IP guard' }
        } else {
            $deadline = [DateTime]::UtcNow.AddSeconds(12)
            while (!(Test-Path $resumeMarker) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 250 }
            if (!(Test-Path $resumeMarker)) { throw 'Previously requested managed profile was not restored' }
        }
        Write-Host "Verified update transaction smoke (rollback=$Rollback, IP-blocked=$Blocked, hung=$Hung)"
    } catch {
        foreach ($name in @("data/update-phase.txt","data/startup-error.txt","startup-error.txt")) { $p=Join-Path $root $name; if (Test-Path $p) { Write-Host "$name : $(Get-Content $p -Raw)" } }
        throw
    } finally {
        if ($proc -and !$proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
        Stop-Fixture $root
        Start-Sleep -Milliseconds 500
        Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
    }
}
$env:WGPU_BACKEND = 'dx12'
$env:NO_PROXY = '127.0.0.1,localhost'
Invoke-Fixture $false
Invoke-Fixture $true
Invoke-Fixture $true $false $true
Invoke-Fixture $false $true
Invoke-Fixture $false $false $false $true
