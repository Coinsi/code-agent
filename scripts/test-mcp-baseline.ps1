[CmdletBinding()]
param(
    [switch]$ListOnly,
    [string]$ResultsDirectory,
    [string]$TargetDirectory
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$upstreamRoot = Join-Path $projectRoot 'vendor/codex/codex-rs'
$lock = Get-Content -LiteralPath (Join-Path $projectRoot 'upstream.lock.json') -Raw | ConvertFrom-Json
$cases = @(
    @{ id='stdio-modern'; target='mcp_2026_stdio'; name='modern_local_stdio_discovers_metadata_only_identity_and_drives_mrtr'; versions=@('2026-07-28') },
    @{ id='stdio-legacy'; target='mcp_2026_stdio'; name='legacy_stdio_supports_sep1034_defaults_without_the_rollout_flag'; versions=@('2025-06-18') },
    @{ id='stdio-fallback'; target='mcp_2026_stdio'; name='modern_stdio_safely_falls_back_to_legacy_elicitation'; versions=@('2026-07-28','2025-06-18') },
    @{ id='http-modern'; target='mcp_2026_discovery'; name='modern_mode_uses_sdk_discovery_and_self_contained_request_metadata'; versions=@('2026-07-28') },
    @{ id='http-legacy'; target='mcp_2026_discovery'; name='legacy_mode_never_probes_server_discovery'; versions=@('2025-06-18') },
    @{ id='http-negotiation'; target='mcp_2026_discovery'; name='modern_mode_negotiates_a_server_selected_legacy_protocol_version'; versions=@('2025-11-25','2025-03-26','2024-11-05') },
    @{ id='http-no-unproven-downgrade'; target='mcp_2026_discovery'; name='modern_discovery_never_downgrades_without_valid_legacy_only_version_evidence'; versions=@('2026-07-28') }
)
foreach ($case in $cases) {
    $case.arguments = @('test','--locked','-p','codex-rmcp-client','--test',$case.target,$case.name,'--','--exact','--nocapture','--test-threads=1')
}
if ($ListOnly) {
    [ordered]@{ upstream_commit=$lock.commit; working_directory=$upstreamRoot; cases=$cases } | ConvertTo-Json -Depth 8
    return
}

& (Join-Path $PSScriptRoot 'fetch-upstream.ps1') -VerifyOnly
if (-not $ResultsDirectory) {
    $ResultsDirectory = Join-Path $projectRoot ('evals/runs/m0-mcp-' + [DateTime]::UtcNow.ToString('yyyyMMddTHHmmssZ'))
}
if (Test-Path -LiteralPath $ResultsDirectory) { throw 'Results directory already exists; use a new directory to preserve previous evidence.' }
New-Item -ItemType Directory -Path $ResultsDirectory -Force | Out-Null
$ResultsDirectory = [IO.Path]::GetFullPath($ResultsDirectory)
if (-not $TargetDirectory) { $TargetDirectory = Join-Path $projectRoot 'target' }
$oldPath = $env:Path
$oldTarget = $env:CARGO_TARGET_DIR
$summary = [ordered]@{
    schema_version=1
    suite='m0-upstream-mcp-baseline'
    upstream_commit=$lock.commit
    rust_toolchain=$lock.rust_toolchain
    rmcp_revision='98a54789b80110ad210495c4ad845c89e1980471'
    rmcp_version='3.5.1'
    started_at=[DateTime]::UtcNow.ToString('o')
    os=[Environment]::OSVersion.VersionString
    product_mcp_enabled=$false
    evidence_kind='actual upstream Rust client against deterministic loopback/stdio fixture servers'
    cases=@()
    status='running'
}
$resultPath = Join-Path $ResultsDirectory 'result.json'
try {
    $cargoBin = Join-Path $env:USERPROFILE '.cargo/bin'
    $env:Path = "$cargoBin;$oldPath"
    $env:CARGO_TARGET_DIR = [IO.Path]::GetFullPath($TargetDirectory)
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $vsRoot = & $vswhere -latest -products '*' -property installationPath
        if ($vsRoot) {
            $cmakeBin = Join-Path $vsRoot 'Common7/IDE/CommonExtensions/Microsoft/CMake/CMake/bin'
            $ninjaBin = Join-Path $vsRoot 'Common7/IDE/CommonExtensions/Microsoft/CMake/Ninja'
            $env:Path = "$cmakeBin;$ninjaBin;$env:Path"
        }
    }
    Push-Location $upstreamRoot
    try {
        foreach ($case in $cases) {
            $logPath = Join-Path $ResultsDirectory ($case.id + '.log')
            $timer = [Diagnostics.Stopwatch]::StartNew()
            $arguments = $case.arguments
            & cargo @arguments 2>&1 | Tee-Object -FilePath $logPath
            $cargoExit = $LASTEXITCODE
            $timer.Stop()
            $log = Get-Content -LiteralPath $logPath -Raw
            # Exit zero with an accidentally filtered-out test is not a pass.
            $passed = $cargoExit -eq 0 -and $log -match 'running 1 test' -and $log -match 'test result: ok\. 1 passed; 0 failed; 0 ignored'
            $summary.cases += [ordered]@{
                id=$case.id; test_target=$case.target; test_name=$case.name
                protocol_versions=$case.versions; arguments=$arguments
                exit_code=$cargoExit; passed=$passed; elapsed_ms=$timer.ElapsedMilliseconds
                log=[IO.Path]::GetFileName($logPath)
            }
            $summary | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $resultPath -Encoding utf8
            if ($cargoExit -ne 0 -and $log -notmatch 'running 1 test') {
                throw "MCP test build failed; no protocol pass recorded. See $logPath"
            }
        }
    } finally { Pop-Location }
    $failed = @($summary.cases | Where-Object { -not $_.passed })
    $summary.status = if ($failed.Count -eq 0) { 'passed' } else { 'failed' }
    $summary.completed_at = [DateTime]::UtcNow.ToString('o')
    $summary | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $resultPath -Encoding utf8
    if ($failed.Count -gt 0) { throw "MCP baseline failed; see $resultPath" }
    Write-Output "MCP baseline passed: $resultPath"
} catch {
    $summary.status = 'failed'
    $summary.error = $_.Exception.Message
    $summary.completed_at = [DateTime]::UtcNow.ToString('o')
    $summary | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $resultPath -Encoding utf8
    throw
} finally {
    $env:Path = $oldPath
    $env:CARGO_TARGET_DIR = $oldTarget
}
