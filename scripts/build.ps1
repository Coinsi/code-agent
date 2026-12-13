param(
    [ValidateSet('product','release','upstream','test','lint','launcher')][string]$Action = 'product',
    [switch]$Unlocked
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$cargoBin = Join-Path ([Environment]::GetFolderPath('UserProfile')) '.cargo/bin'
$env:Path = $cargoBin + [IO.Path]::PathSeparator + $env:Path
$vswhere = if ($IsWindows) { Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe' } else { $null }
if ($vswhere -and (Test-Path -LiteralPath $vswhere)) {
    $vsRoot = & $vswhere -latest -products '*' -property installationPath
    $cmakeBin = Join-Path $vsRoot 'Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin'
    $ninjaBin = Join-Path $vsRoot 'Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja'
    $env:Path = "$cmakeBin;$ninjaBin;$env:Path"
}
$env:CARGO_TARGET_DIR = if ($Action -eq 'release') { Join-Path $projectRoot 'target/optimized' } else { Join-Path $projectRoot 'target' }
[string[]]$lockArgs = if ($Unlocked) { @() } else { @('--locked') }
Push-Location $projectRoot
try {
    switch ($Action) {
        'product' { & cargo build @lockArgs -p codeagent-cli }
        'release' { & cargo build @lockArgs -p codeagent-cli --release }
        'launcher' {
            if (-not $IsWindows) { throw "The Explorer launcher is Windows-only" }
            $outputDir = Join-Path $projectRoot 'target/optimized/release'
            New-Item -ItemType Directory -Force -Path $outputDir | Out-Null
            & rustc --edition 2024 -D warnings -C opt-level=s scripts/desktop-launcher.rs -o (Join-Path $outputDir 'CodeAgent Desktop.exe')
        }
        'upstream' {
            Push-Location (Join-Path $projectRoot 'vendor\codex\codex-rs')
            try { & cargo build @lockArgs -p codex-thread-manager-sample } finally { Pop-Location }
        }
        'test' { & cargo test @lockArgs -p codeagent-config -p codeagent-protocol -p codeagent-engine -p codeagent-cli }
        'lint' { & cargo clippy @lockArgs -p codeagent-config -p codeagent-protocol -p codeagent-engine -p codeagent-cli --all-targets -- -D warnings }
    }
    if ($LASTEXITCODE -ne 0) { throw "$Action failed with exit code $LASTEXITCODE" }
} finally { Pop-Location }
