# Windows-only publication; no build or test command. Recover by rerunning only this failed job.
$ErrorActionPreference = 'Stop'
$env:GIT_TERMINAL_PROMPT='0'
if ($env:GITHUB_REPOSITORY -ne 'lgg/mcp-tunnel-deck') { throw 'Invalid release repository' }
$branch=$env:GITHUB_REF_NAME
$tag=$env:RELEASE_TAG
if ($tag -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+$' -or ($branch -ne 'master' -and $branch -ne 'feature/visual-polish-50' -and $branch -ne "release/$tag")) { throw 'Invalid release context' }
$api="$env:GITHUB_API_URL/repos/$env:GITHUB_REPOSITORY"
$headers=@{Authorization="Bearer $env:GH_TOKEN";Accept='application/vnd.github+json';'X-GitHub-Api-Version'='2022-11-28'}
function Api([string]$Method,[string]$Uri,$Body=$null) {
  $params=@{UseBasicParsing=$true;Method=$Method;Uri=$Uri;Headers=$headers}
  if ($null -ne $Body) { $params.ContentType='application/json';$params.Body=[Text.Encoding]::UTF8.GetBytes(($Body | ConvertTo-Json -Depth 10 -Compress)) }
  Invoke-RestMethod @params
}
function RunGit([string[]]$Arguments) {
  $result=& git @Arguments
  if ($LASTEXITCODE -ne 0) { throw "Git command failed: $($Arguments[0])" }
  $result
}
function GitValue([string[]]$Arguments) { (RunGit $Arguments | Out-String).Trim() }
function RefSha([string]$Ref) {
  $line=GitValue @('ls-remote','--heads','origin',$Ref)
  if (!$line) { return '' }
  ($line -split '\s+')[0]
}
function SameGates([string]$Target) {
  & node scripts/release-reuse.cjs same-gates $env:GITHUB_SHA $Target
  if ($LASTEXITCODE -ne 0) { throw 'Verification recipe changed; reuse the ZIP and run only the affected stage' }
}
function SameInputs([string]$Source,[string]$Target) {
  & node scripts/release-reuse.cjs same $Source $Target
  if ($LASTEXITCODE -ne 0) { throw 'Functional build inputs changed; a new build is required' }
}
& node scripts/release-reuse.cjs verify verified HEAD $tag
if ($LASTEXITCODE -ne 0) { throw 'Verified archive validation failed' }
$manifest=Get-Content verified/verified.json -Raw | ConvertFrom-Json
$asset=$manifest.archive
$zip=(Resolve-Path "verified/$asset").Path
$sum=(Resolve-Path "verified/$asset.sha256").Path
$sha=$manifest.sha
$prNum=[int]$manifest.pr
RunGit @('fetch','origin','+refs/heads/master:refs/remotes/origin/master')
if ($branch -eq 'master') {
  $merged=GitValue @('rev-parse','origin/master')
  SameInputs $sha $merged
  SameGates $merged
} else {
  $query=[Uri]::EscapeDataString("lgg:$branch")
  $candidates=@(Api GET "$api/pulls?state=all&base=master&head=$query&per_page=100")
  $open=@($candidates | Where-Object { $_.state -eq 'open' })
  if ($open.Count -gt 1) { throw 'Ambiguous release PR' }
  if ($open.Count -eq 1) { $pr=Api GET "$api/pulls/$($open[0].number)" }
  else {
    $previous=@($candidates | Where-Object { $_.merged_at } | Sort-Object merged_at -Descending)
    if (!$previous.Count) { throw 'No open or merged release PR' }
    $pr=Api GET "$api/pulls/$($previous[0].number)"
  }
  $prNum=[int]$pr.number
  if (!$pr.merged) {
    if ($pr.draft -or $pr.head.repo.full_name -ne $env:GITHUB_REPOSITORY) { throw 'Release requires ready same-repository PR' }
    $head=$pr.head.sha
    $base=RefSha 'refs/heads/master'
    RunGit @('fetch','origin',("+refs/heads/"+$branch+":refs/remotes/origin/"+$branch))
    if ((RefSha "refs/heads/$branch") -ne $head) { throw 'Release head changed during inspection; retry publication only' }
    SameInputs $sha $head
    $tree=GitValue @('merge-tree','--write-tree',$base,$head)
    SameInputs $sha $tree
    SameGates $tree
    if ((RefSha 'refs/heads/master') -ne $base -or (RefSha "refs/heads/$branch") -ne $head) { throw 'Branch moved; retry publication only' }
    $merge=Api PUT "$api/pulls/$prNum/merge" @{sha=$head;merge_method='merge'}
    if (!$merge.merged) { throw 'GitHub refused the merge; retry publication only' }
    $pr=Api GET "$api/pulls/$prNum"
  }
  if (!$pr.merged) { throw 'Release PR not merged' }
  $merged=$pr.merge_commit_sha
  RunGit @('fetch','origin','+refs/heads/master:refs/remotes/origin/master')
  RunGit @('merge-base','--is-ancestor',$merged,'origin/master')
  SameInputs $sha $merged
  SameGates $merged
}
# Draft is resumable: publication only after both exact assets are present.
$release=$null
try { $release=Api GET "$api/releases/tags/$tag" } catch {
  if (!$_.Exception.Response -or [int]$_.Exception.Response.StatusCode -ne 404) { throw }
}
if (!$release) {
  $allReleases=Api GET "$api/releases?per_page=100"
  $found=@($allReleases | Where-Object { $_.tag_name -eq $tag })
  if ($found.Count -gt 1) { throw 'Ambiguous release tag' }
  if ($found.Count -eq 1) { $release=$found[0] }
}
if (!$release) {
  $notes=(Get-Content CHANGELOG.md -Raw -Encoding UTF8) -split '(?m)^## ',3
  $body=if ($notes.Count -gt 1) { ($notes[1] -replace '^[^\r\n]*\r?\n','').Trim() } else { 'Windows portable release.' }
  $body+=[Environment]::NewLine+[Environment]::NewLine+'Verified on GitHub-hosted Windows x64. Physical/live acceptance: #26.'
  $release=Api POST "$api/releases" @{tag_name=$tag;target_commitish=$merged;name="TunnelDeck $tag - Windows x64 Portable";body=$body;draft=$true;prerelease=$false}
}
if ($release.tag_name -ne $tag -or $release.prerelease) { throw 'Release identity mismatch' }
$tagSha=GitValue @('ls-remote','origin',"refs/tags/$tag")
if ($tagSha) {
  # Keep existing tags immutable, including an older docs-only compatible commit.
  RunGit @('fetch','--no-tags','origin',"refs/tags/$tag")
  $target=GitValue @('rev-parse','FETCH_HEAD^{commit}')
  SameInputs $sha $target
  RunGit @('merge-base','--is-ancestor',$target,'origin/master')
  $merged=$target
} elseif (!$release.draft) { throw 'Published release tag missing' }
elseif ($release.target_commitish -ne $merged) {
  # No tag yet: reuse the existing draft and verified ZIP at the compatible merged revision.
  if ($release.target_commitish -match '^[0-9a-f]{40}
foreach ($file in @($zip,$sum)) {
  $name=[IO.Path]::GetFileName($file)
  $digest=(Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
  $allAssets=Api GET "$api/releases/$($release.id)/assets?per_page=100"
  $assets=@($allAssets | Where-Object {$_.name -eq $name})
  if ($assets.Count -eq 0 -and $release.draft) {
    $upload=$release.upload_url -replace '\{\?name,label\}$',''
    if (([Uri]$upload).Scheme -ne 'https' -or ([Uri]$upload).Host -ne 'uploads.github.com') { throw 'Unexpected upload origin' }
    $assetResult=Invoke-RestMethod -UseBasicParsing -Headers $headers -Method Post -Uri ($upload+'?name='+[Uri]::EscapeDataString($name)) -ContentType 'application/octet-stream' -InFile $file
    # Query the persisted asset metadata; the upload response may precede the digest.
    for ($i=0;$i -lt 10;$i++) {
      $allAssets=Api GET "$api/releases/$($release.id)/assets?per_page=100"
  $assets=@($allAssets | Where-Object {$_.name -eq $name})
      if ($assets.Count -eq 1 -and $assets[0].digest) { break }
      Start-Sleep -Seconds 2
    }
  }
  if ($assets.Count -ne 1 -or $assets[0].state -ne 'uploaded' -or $assets[0].size -ne (Get-Item -LiteralPath $file).Length -or $assets[0].digest -ne "sha256:$digest") { throw "Release asset integrity mismatch: $name" }
}
if ($release.draft) { $release=Api PATCH "$api/releases/$($release.id)" @{draft=$false;prerelease=$false;make_latest='true'} }
if ($release.draft -or $release.prerelease) { throw 'Stable release was not published' }
$tagSha=GitValue @('ls-remote','origin',"refs/tags/$tag")
if (!$tagSha) { throw 'Published tag missing' }
RunGit @('fetch','--no-tags','origin',"refs/tags/$tag")
$publishedCommit=GitValue @('rev-parse','FETCH_HEAD^{commit}')
SameInputs $sha $publishedCommit
RunGit @('merge-base','--is-ancestor',$publishedCommit,'origin/master')
$actual=RefSha "refs/heads/$branch"
if ($branch -ne 'master' -and $pr -and $pr.merged -and $actual -eq $pr.head.sha) { RunGit @('push',("--force-with-lease=refs/heads/"+$branch+":"+$actual),'origin',":refs/heads/$branch") }
elseif ($branch -ne 'master' -and $actual) { Write-Warning 'Release branch changed; preserving it' }
Write-Host "Verified Windows release $tag, PR #$prNum, merge $merged"

# Also run after GITHUB_TOKEN merges, which do not trigger push workflows.
& (Join-Path $PSScriptRoot 'prune-integrated-branches.ps1')
) { SameInputs $sha $release.target_commitish }
  $release=Api PATCH "$api/releases/$($release.id)" @{target_commitish=$merged}
}
foreach ($file in @($zip,$sum)) {
  $name=[IO.Path]::GetFileName($file)
  $digest=(Get-FileHash $file -Algorithm SHA256).Hash.ToLowerInvariant()
  $allAssets=Api GET "$api/releases/$($release.id)/assets?per_page=100"
  $assets=@($allAssets | Where-Object {$_.name -eq $name})
  if ($assets.Count -eq 0 -and $release.draft) {
    $upload=$release.upload_url -replace '\{\?name,label\}$',''
    if (([Uri]$upload).Scheme -ne 'https' -or ([Uri]$upload).Host -ne 'uploads.github.com') { throw 'Unexpected upload origin' }
    $assetResult=Invoke-RestMethod -UseBasicParsing -Headers $headers -Method Post -Uri ($upload+'?name='+[Uri]::EscapeDataString($name)) -ContentType 'application/octet-stream' -InFile $file
    # Query the persisted asset metadata; the upload response may precede the digest.
    for ($i=0;$i -lt 10;$i++) {
      $allAssets=Api GET "$api/releases/$($release.id)/assets?per_page=100"
  $assets=@($allAssets | Where-Object {$_.name -eq $name})
      if ($assets.Count -eq 1 -and $assets[0].digest) { break }
      Start-Sleep -Seconds 2
    }
  }
  if ($assets.Count -ne 1 -or $assets[0].state -ne 'uploaded' -or $assets[0].size -ne (Get-Item -LiteralPath $file).Length -or $assets[0].digest -ne "sha256:$digest") { throw "Release asset integrity mismatch: $name" }
}
if ($release.draft) { $release=Api PATCH "$api/releases/$($release.id)" @{draft=$false;prerelease=$false;make_latest='true'} }
if ($release.draft -or $release.prerelease) { throw 'Stable release was not published' }
$tagSha=GitValue @('ls-remote','origin',"refs/tags/$tag")
if (!$tagSha -or ($tagSha -split '\s+')[0] -ne $merged) { throw 'Published tag does not match tested merge' }
$actual=RefSha "refs/heads/$branch"
if ($branch -ne 'master' -and $pr -and $pr.merged -and $actual -eq $pr.head.sha) { RunGit @('push',("--force-with-lease=refs/heads/"+$branch+":"+$actual),'origin',":refs/heads/$branch") }
elseif ($branch -ne 'master' -and $actual) { Write-Warning 'Release branch changed; preserving it' }
Write-Host "Verified Windows release $tag, PR #$prNum, merge $merged"

# Also run after GITHUB_TOKEN merges, which do not trigger push workflows.
& (Join-Path $PSScriptRoot 'prune-integrated-branches.ps1')
