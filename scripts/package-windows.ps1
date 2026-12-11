param(
    [string]$AppBin = "workbench-demo",
    [string]$Version = "0.1.0",
    [string]$Features = "gpui-host"
)

$ErrorActionPreference = "Stop"
cargo build --release -p $AppBin --features $Features

$OutDir = "dist\windows"
$Stage = Join-Path $OutDir "$AppBin-$Version"
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path $Stage | Out-Null

Copy-Item "target\release\$AppBin.exe" (Join-Path $Stage "$AppBin.exe")

$Arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLower()
$Archive = Join-Path $OutDir "$AppBin-$Version-windows-$Arch.zip"
if (Test-Path $Archive) { Remove-Item -Force $Archive }
Compress-Archive -Path "$Stage\*" -DestinationPath $Archive

$Hash = (Get-FileHash -Algorithm SHA256 $Archive).Hash.ToLower()
"$Hash  $(Split-Path $Archive -Leaf)" | Set-Content -Encoding ASCII "$Archive.sha256"
Write-Host "Packaged Windows archive: $Archive"
