[CmdletBinding()]
param([switch]$VerifyOnly)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$lock = Get-Content -LiteralPath (Join-Path $projectRoot 'upstream.lock.json') -Raw | ConvertFrom-Json
if ($lock.schema_version -ne 1 -or $lock.commit -notmatch '^[0-9a-f]{40}$') {
    throw 'Unsupported or invalid upstream lock.'
}
$vendorRoot = [IO.Path]::GetFullPath((Join-Path $projectRoot 'vendor'))
$destination = [IO.Path]::GetFullPath((Join-Path $projectRoot $lock.destination))
if (-not $destination.StartsWith($vendorRoot + [IO.Path]::DirectorySeparatorChar, [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Locked upstream destination must be inside vendor/.'
}

function Invoke-UpstreamGit {
    param([string[]]$GitArguments)
    $result = & git @GitArguments
    if ($LASTEXITCODE -ne 0) { throw "git failed with exit code $LASTEXITCODE" }
    return $result
}

if (-not (Test-Path -LiteralPath $destination)) {
    if ($VerifyOnly) { throw 'Upstream is missing; run without -VerifyOnly to fetch it.' }
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    Invoke-UpstreamGit @('init', $destination) | Out-Null
    Invoke-UpstreamGit @('-C', $destination, 'remote', 'add', 'origin', $lock.repository)
} elseif (-not (Test-Path -LiteralPath (Join-Path $destination '.git'))) {
    throw 'Existing upstream destination is not a Git checkout; it will not be overwritten.'
}

$remote = Invoke-UpstreamGit @('-C', $destination, 'remote', 'get-url', 'origin')
if ($remote -ne $lock.repository) { throw 'Upstream origin differs from the lock; refusing to change it.' }
$status = Invoke-UpstreamGit @('-C', $destination, 'status', '--porcelain')
if ($status) { throw 'Upstream has local modifications; preserve them before fetching/verifying.' }

if (-not $VerifyOnly) {
    Invoke-UpstreamGit @('-C', $destination, '-c', 'core.longpaths=true', 'fetch', '--depth', '1', 'origin', $lock.commit)
    Invoke-UpstreamGit @('-C', $destination, '-c', 'core.longpaths=true', '-c', 'core.autocrlf=false', 'checkout', '--detach', $lock.commit)
}
$actualCommit = Invoke-UpstreamGit @('-C', $destination, 'rev-parse', 'HEAD')
$actualTree = Invoke-UpstreamGit @('-C', $destination, 'rev-parse', 'HEAD^{tree}')
if ($actualCommit -ne $lock.commit -or $actualTree -ne $lock.tree) { throw 'Upstream Git identity does not match the lock.' }
foreach ($entry in $lock.sha256.PSObject.Properties) {
    $actualHash = (Get-FileHash -LiteralPath (Join-Path $destination $entry.Name) -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $entry.Value) { throw "Hash mismatch: $($entry.Name)" }
}
[ordered]@{
    status = 'verified'
    commit = $actualCommit
    tree = $actualTree
    destination = $destination
    checked_files = $lock.sha256.PSObject.Properties.Name.Count
} | ConvertTo-Json
