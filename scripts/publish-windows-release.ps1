# Windows-only publication; no build or test command. Recover by rerunning only this failed job.
$ErrorActionPreference = 'Stop'
$env:GIT_TERMINAL_PROMPT='0'
if ($env:GITHUB_REPOSITORY -ne 'lgg/mcp-tunnel-deck' -or $env:GITHUB_REF_NAME -notmatch '^release/(v[0-9]+\.[0-9]+\.[0-9]+)$') { throw 'Invalid release context' }
$branch=$env:GITHUB_REF_NAME
$tag=$Matches[1]
$sha=$env:GITHUB_SHA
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
$manifest=Get-Content verified/verified.json -Raw | ConvertFrom-Json
$asset="TunnelDeck-$tag-windows-x64.zip"
if ($manifest.schema -ne 1 -or $manifest.sha -ne $sha -or $manifest.tag -ne $tag -or $manifest.archive -ne $asset -or $manifest.digest -notmatch '^[0-9a-f]{64}$') { throw 'Artifact/source identity mismatch' }
$zip=(Resolve-Path "verified/$asset").Path
$sum=(Resolve-Path "verified/$asset.sha256").Path
if ((Get-FileHash $zip -Algorithm SHA256).Hash.ToLowerInvariant() -ne $manifest.digest) { throw 'Archive hash mismatch' }
if ((Get-Content $sum -Raw).Trim() -ne "$($manifest.digest)  $asset") { throw 'Checksum file mismatch' }
if ((Get-FileHash Cargo.lock -Algorithm SHA256).Hash.ToLowerInvariant() -ne $manifest.lock) { throw 'Lockfile mismatch' }
if ((GitValue @('rev-parse','HEAD')) -ne $sha) { throw 'Wrong checkout' }
$prNum=[int]$manifest.pr
if ($prNum -le 0) { throw 'Missing verified PR number' }
$pr=Api GET "$api/pulls/$prNum"
if ($pr.head.sha -ne $sha -or $pr.head.ref -ne $branch -or $pr.base.ref -ne 'master') { throw 'Verified PR identity changed' }
if (!$pr.merged) {
  if ($pr.state -ne 'open' -or (RefSha "refs/heads/$branch") -ne $sha) { throw 'Release branch changed or PR closed' }
  $base=RefSha 'refs/heads/master'
  RunGit @('fetch','origin','+refs/heads/master:refs/remotes/origin/master')
  RunGit @('merge-base','--is-ancestor',$base,$sha)
  for ($i=0;$i -lt 20;$i++) {
    $pr=Api GET "$api/pulls/$prNum"
    if ($pr.merged) { break }
    if ($pr.head.sha -ne $sha -or $pr.base.sha -ne $base -or (RefSha 'refs/heads/master') -ne $base -or (RefSha "refs/heads/$branch") -ne $sha) { throw 'Source or base changed while merging' }
    if ($pr.mergeable -eq $true) {
      $merge=Api PUT "$api/pulls/$prNum/merge" @{sha=$sha;merge_method='merge'}
      if (!$merge.merged) { throw 'GitHub refused the merge' }
      break
    }
    Start-Sleep -Seconds 3
  }
  $pr=Api GET "$api/pulls/$prNum"
}
if (!$pr.merged -or $pr.head.sha -ne $sha) { throw 'Verified PR not merged' }
$merged=$pr.merge_commit_sha
RunGit @('fetch','origin','+refs/heads/master:refs/remotes/origin/master')
RunGit @('merge-base','--is-ancestor',$sha,$merged)
RunGit @('merge-base','--is-ancestor',$merged,'origin/master')
if ((GitValue @('rev-parse',"$sha^{tree}")) -ne (GitValue @('rev-parse',"$merged^{tree}"))) { throw 'Merged tree differs from tested tree' }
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
if ($release.draft -and $release.target_commitish -ne $merged) { throw 'Existing draft belongs to another commit' }
$tagSha=GitValue @('ls-remote','origin',"refs/tags/$tag")
if ($tagSha -and ($tagSha -split '\s+')[0] -ne $merged) { throw 'Existing tag is not the verified merge' }
if (!$release.draft -and !$tagSha) { throw 'Published release tag missing' }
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
if ($actual -eq $sha) { RunGit @('push',("--force-with-lease=refs/heads/"+$branch+":"+$sha),'origin',":refs/heads/$branch") }
elseif ($actual) { Write-Warning 'Release branch changed; preserving it' }
Write-Host "Verified Windows release $tag, PR #$prNum, merge $merged"

# GitHub auto-deletes the merged PR head only. Prune integrated staging branches in
# our owned namespaces, never branches with unique commits or an open PR.
$page=1
$allBranches=@()
do {
  $branches=@(Api GET "$api/branches?per_page=100&page=$page")
  $allBranches+=$branches
  $page++
} while ($branches.Count -eq 100)
foreach ($candidate in $allBranches) {
    $name=[string]$candidate.name
    $head=[string]$candidate.commit.sha
    if ($candidate.protected -or $name -notmatch '^(roadmap|fix|release)/[A-Za-z0-9._/-]+ -or $name -eq $branch) { continue }
    if ($head -notmatch '^[0-9a-f]{40}$') { continue }
    $headQuery=[Uri]::EscapeDataString("lgg:$name")
    $baseQuery=[Uri]::EscapeDataString($name)
    if (@(Api GET "$api/pulls?state=open&head=$headQuery").Count -or @(Api GET "$api/pulls?state=open&base=$baseQuery").Count) { continue }
    RunGit @('fetch','origin',"+refs/heads/${name}:refs/remotes/origin/$name")
    if ((RefSha "refs/heads/$name") -ne $head) { continue }
    & git merge-base --is-ancestor $head origin/master
    if ($LASTEXITCODE -eq 0) { RunGit @('push',("--force-with-lease=refs/heads/"+$name+":"+$head),'origin',":refs/heads/$name") }
    elseif ($LASTEXITCODE -ne 1) { throw 'Unable to verify staging branch ancestry' }
}
 -or $name -eq $branch) { continue }
    if ($head -notmatch '^[0-9a-f]{40}$') { continue }
    $headQuery=[Uri]::EscapeDataString("lgg:$name")
    $baseQuery=[Uri]::EscapeDataString($name)
    if (@(Api GET "$api/pulls?state=open&head=$headQuery").Count -or @(Api GET "$api/pulls?state=open&base=$baseQuery").Count) { continue }
    RunGit @('fetch','origin',"+refs/heads/${name}:refs/remotes/origin/$name")
    if ((RefSha "refs/heads/$name") -ne $head) { continue }
    & git merge-base --is-ancestor $head origin/master
    if ($LASTEXITCODE -eq 0) { RunGit @('push',("--force-with-lease=refs/heads/"+$name+":"+$head),'origin',":refs/heads/$name") }
    elseif ($LASTEXITCODE -ne 1) { throw 'Unable to verify staging branch ancestry' }
}
