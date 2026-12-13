# This build-host-only OpenGL driver belongs next to a disposable executable.
# Never install DLLs in a system directory or include them in downloads.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$Directory
)
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true') { throw 'For a Windows Actions runner only' }
$inputFile = Get-Item -LiteralPath $Binary
$dir = (New-Item -ItemType Directory -Path $Directory).FullName
$source = 'https://github.com/mmozeiko/build-mesa/releases/download/26.3.2/mesa-llvmpipe-x64-26.3.2.7z'
$expected = '904093888e5ddd8a07388929341a75499f45ff6c5c2927fe2ad071a6ad004de8'
$archive = Join-Path $dir 'mesa.7z'
Invoke-WebRequest -Uri $source -OutFile $archive -MaximumRetryCount 2 -RetryIntervalSec 2
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expected) { throw 'Mesa checksum mismatch' }
& "$env:ProgramFiles\7-Zip\7z.exe" e $archive -r opengl32.dll "-o$dir" -y | Out-Host
if ($LASTEXITCODE -or !(Test-Path -LiteralPath (Join-Path $dir 'opengl32.dll') -PathType Leaf)) {
    throw 'Missing Mesa OpenGL implementation'
}
$out = Join-Path $dir 'codeagent.exe'
Copy-Item -LiteralPath $inputFile.FullName -Destination $out
if ((Get-FileHash -LiteralPath $out).Hash -ne (Get-FileHash -LiteralPath $inputFile.FullName).Hash) {
    throw 'Desktop executable changed'
}
$out
