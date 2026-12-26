# Builds dist/MServer-<version>-windows-x64.zip. Run on Windows: pwsh scripts/package-windows.ps1
$ErrorActionPreference = 'Stop'
Set-Location "$PSScriptRoot/.."
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$folder = 'target/package/MServer'
if (Test-Path $folder) { Remove-Item $folder -Recurse -Force }
$null = New-Item -ItemType Directory -Force $folder, dist
Copy-Item target/release/mserver.exe "$folder/MServer.exe"
Copy-Item LICENSE.md $folder
$zip = "dist/MServer-$version-windows-x64.zip"
Compress-Archive -Path $folder -DestinationPath $zip -Force
"$zip"
