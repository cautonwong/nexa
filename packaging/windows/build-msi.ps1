param(
    [Parameter(Mandatory=$true)][string]$BinPath,
    [Parameter(Mandatory=$true)][string]$Version,
    [Parameter(Mandatory=$true)][string]$OutDir
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# WiX expects numeric Major.Minor.Patch
$CleanVersion = ($Version -replace '^v', '') -replace '-.*$', ''
$MsiOut = Join-Path $OutDir "NexaMeterStudio-$CleanVersion-x86_64.msi"

if (Get-Command wix -ErrorAction SilentlyContinue) {
    wix build packaging/windows/nexa-meter-studio.wxs `
        -d "AppVersion=$CleanVersion" `
        -d "BinPath=$BinPath" `
        -o $MsiOut
    if ($env:WINDOWS_SIGN_PFX -and (Get-Command signtool -ErrorAction SilentlyContinue)) {
        signtool sign /f $env:WINDOWS_SIGN_PFX /p $env:WINDOWS_SIGN_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $MsiOut
    }
    Write-Host "Built Windows MSI: $MsiOut"
} else {
    $ZipOut = Join-Path $OutDir "NexaMeterStudio-$CleanVersion-x86_64-portable.zip"
    Compress-Archive -Path $BinPath, "README.md" -DestinationPath $ZipOut -Force
    Write-Host "wix CLI not installed; packaged portable Windows ZIP: $ZipOut"
}
