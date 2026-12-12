# Windows PowerShell 5.1 compatible. No build, test or release mutation.
$ErrorActionPreference='Stop'
$env:GIT_TERMINAL_PROMPT='0'
if ($env:GITHUB_REPOSITORY -ne 'lgg/mcp-tunnel-deck' -or !$env:GH_TOKEN) { throw 'Invalid cleanup context' }
$api="$env:GITHUB_API_URL/repos/$env:GITHUB_REPOSITORY"
$headers=@{Authorization="Bearer $env:GH_TOKEN";Accept='application/vnd.github+json';'X-GitHub-Api-Version'='2022-11-28'}
function Get-Items([string]$Uri) {
  # Enumerate JSON records explicitly so an empty array produces no objects.
  $response=Invoke-WebRequest -UseBasicParsing -Headers $headers -Uri $Uri
  $raw=ConvertFrom-Json -InputObject $response.Content
  foreach ($item in $raw) { if ($null -ne $item) { Write-Output $item } }
}
function RunGit([string[]]$Arguments) {
  $result=& git @Arguments
  if ($LASTEXITCODE -ne 0) { throw "Git command failed: $($Arguments[0])" }
  $result
}
function RefSha([string]$Ref) {
  $line=(RunGit @('ls-remote','--heads','origin',$Ref) | Out-String).Trim()
  if (!$line) { return '' }
  ($line -split '\s+')[0]
}
RunGit @('fetch','origin','+refs/heads/master:refs/remotes/origin/master')
$allBranches=@()
$page=1
do {
  $branches=@(Get-Items "$api/branches?per_page=100&page=$page")
  $allBranches+=$branches
  $page++
} while ($branches.Count -eq 100)
$deleted=0
foreach ($candidate in $allBranches) {
  $name=[string]$candidate.name
  $head=[string]$candidate.commit.sha
  if ($candidate.protected -or $name -notmatch '^(roadmap|fix|release)/[A-Za-z0-9._/-]+$' -or $head -notmatch '^[0-9a-f]{40}$') { continue }
  $headQuery=[Uri]::EscapeDataString("lgg:$name")
  $baseQuery=[Uri]::EscapeDataString($name)
  if (@(Get-Items "$api/pulls?state=open&head=$headQuery").Count -gt 0 -or @(Get-Items "$api/pulls?state=open&base=$baseQuery").Count -gt 0) { Write-Host "Preserving $name (open PR)"; continue }
  if ((RefSha "refs/heads/$name") -ne $head) { continue }
  RunGit @('fetch','origin',("+refs/heads/"+$name+":refs/remotes/origin/"+$name))
  & git merge-base --is-ancestor $head origin/master
  $ancestryExit=$LASTEXITCODE
  if ($ancestryExit -eq 1) { Write-Host "Preserving $name (unique commits)"; continue }
  if ($ancestryExit -ne 0) { throw 'Unable to verify staging branch ancestry' }
  if ((RefSha "refs/heads/$name") -ne $head) { continue }
  if (@(Get-Items "$api/pulls?state=open&head=$headQuery").Count -gt 0 -or @(Get-Items "$api/pulls?state=open&base=$baseQuery").Count -gt 0) { continue }
  RunGit @('push',("--force-with-lease=refs/heads/"+$name+":"+$head),'origin',":refs/heads/$name")
  $deleted++
}
Write-Host "Integrated staging branch cleanup complete: $deleted deleted"
