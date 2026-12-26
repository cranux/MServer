# Builds dist/MServer-<version>-windows-x64-setup.exe. Run on Windows, with Inno Setup installed:
#   pwsh scripts/package-windows.ps1 [-Compiler <ISCC.exe>]
param([string]$Compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe")
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
if (-not (Test-Path $Compiler)) { throw "Inno Setup is missing: https://jrsoftware.org/isdl.php" }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
& $Compiler /Qp "/DVersion=$version" "/DNumericVersion=$($version -replace '-.*')" assets/installer/windows.iss
if ($LASTEXITCODE) { exit $LASTEXITCODE }
"dist/MServer-$version-windows-x64-setup.exe"
