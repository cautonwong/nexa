param(
    [Parameter(Mandatory=$true)][string]$BinPath,
    [Parameter(Mandatory=$true)][string]$Version,
    [Parameter(Mandatory=$true)][string]$OutDir,
    [Parameter(Mandatory=$false)][string]$AppId = "nexa-meter-studio"
)

$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$AppCatalog = @{
    "nexa-meter-studio" = @{
        Name         = "Nexa Meter Studio"
        Slug         = "NexaMeterStudio"
        Description  = "Native GPUI Smart Meter and Industrial Fieldbus Workbench"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A01"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221001"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04002"
    }
    "nexa-data-studio" = @{
        Name         = "Nexa Data Studio"
        Slug         = "NexaDataStudio"
        Description  = "Native GPUI SQLite and RFC-4180 CSV Explorer with AI SQL Safety Gate"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A02"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221002"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04003"
    }
    "nexa-binary-inspector" = @{
        Name         = "Nexa Binary Inspector"
        Slug         = "NexaBinaryInspector"
        Description  = "Native Zero-Copy mmap ELF64, Cortex-M, Intel HEX and PCAPng Inspector"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A03"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221003"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04004"
    }
    "nexa-agent-mission-control" = @{
        Name         = "Nexa Agent Mission Control"
        Slug         = "NexaAgentMissionControl"
        Description  = "Multi-Agent MCP 2026-07-28 Approval, SQLite Ledger and SSE Control Plane"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A04"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221004"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04005"
    }
    "nexa-mail" = @{
        Name         = "Nexa Mail"
        Slug         = "NexaMail"
        Description  = "Zero-WebView Ultra-Low-RAM Native Rust Mail, Calendar and Contacts Client"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A05"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221005"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04006"
    }
    "nexa-how-why" = @{
        Name         = "Nexa How and Why"
        Slug         = "NexaHowWhy"
        Description  = "Native GPUI Codebase Mental Model and Git Archaeology Explorer"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A06"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221006"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04007"
    }
    "nexa-desk" = @{
        Name         = "Nexa Desk"
        Slug         = "NexaDesk"
        Description  = "Self-Hosted Customer Support Desk with Live Chat, Help Center and AI Copilot"
        UpgradeCode  = "E4D8B921-4B8F-49F4-8F21-69A87D0E4A07"
        ExeGuid      = "B7C2D115-9A3C-4418-B9E1-7C3F6D221007"
        ShortcutGuid = "A9F1C204-5D1B-42F9-9C72-3A8E11B04008"
    }
}

if (-not $AppCatalog.ContainsKey($AppId)) {
    throw "Unsupported AppId '$AppId'. Expected one of: $($AppCatalog.Keys -join ', ')"
}

$Meta = $AppCatalog[$AppId]
$CleanVersion = ($Version -replace '^v', '') -replace '-.*$', ''
$BinFileName = Split-Path -Leaf $BinPath
$MsiOut = Join-Path $OutDir "$($Meta.Slug)-$CleanVersion-x86_64.msi"

if (Get-Command wix -ErrorAction SilentlyContinue) {
    wix build packaging/windows/nexa-app.wxs `
        -d "AppName=$($Meta.Name)" `
        -d "AppSlug=$($Meta.Slug)" `
        -d "AppDescription=$($Meta.Description)" `
        -d "AppVersion=$CleanVersion" `
        -d "BinPath=$BinPath" `
        -d "BinFileName=$BinFileName" `
        -d "UpgradeCode=$($Meta.UpgradeCode)" `
        -d "ExeGuid=$($Meta.ExeGuid)" `
        -d "ShortcutGuid=$($Meta.ShortcutGuid)" `
        -o $MsiOut
    if ($env:AZURE_SIGN_ENDPOINT -and $env:AZURE_SIGN_ACCOUNT -and $env:AZURE_SIGN_PROFILE -and (Get-Command signtool -ErrorAction SilentlyContinue)) {
        $DlibPath = if ($env:AZURE_SIGN_DLIB) { $env:AZURE_SIGN_DLIB } else { "Azure.CodeSigning.Dlib.dll" }
        $MetaJson = Join-Path $OutDir "azure-signing-meta.json"
        @{
            Endpoint = $env:AZURE_SIGN_ENDPOINT
            CodeSigningAccountName = $env:AZURE_SIGN_ACCOUNT
            CertificateProfileName = $env:AZURE_SIGN_PROFILE
        } | ConvertTo-Json | Set-Content -Path $MetaJson -Encoding UTF8
        signtool sign /v /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 /dlib $DlibPath /dmdf $MetaJson $MsiOut
        Remove-Item -Force -ErrorAction SilentlyContinue $MetaJson
    } elseif ($env:WINDOWS_SIGN_PFX -and (Get-Command signtool -ErrorAction SilentlyContinue)) {
        signtool sign /f $env:WINDOWS_SIGN_PFX /p $env:WINDOWS_SIGN_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $MsiOut
    }
    Write-Host "Built Windows MSI: $MsiOut"
} else {
    $ZipOut = Join-Path $OutDir "$($Meta.Slug)-$CleanVersion-x86_64-portable.zip"
    Compress-Archive -Path $BinPath, "README.md" -DestinationPath $ZipOut -Force
    Write-Host "wix CLI not installed; packaged portable Windows ZIP: $ZipOut"
}
