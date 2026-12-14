param(
    [Parameter(Mandatory = $true)][string]$Bin,
    [string]$TitleSubstring = "Nexa",
    [Parameter(Mandatory = $true)][string]$Out,
    [int]$StartupWaitSeconds = 4
)

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$process = Start-Process -FilePath $Bin -PassThru
try {
    Start-Sleep -Seconds $StartupWaitSeconds
    $root = [System.Windows.Automation.AutomationElement]::RootElement
    $children = $root.FindAll(
        [System.Windows.Automation.TreeScope]::Children,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    $window = $null
    foreach ($child in $children) {
        try {
            if ($child.Current.ProcessId -eq $process.Id -or $child.Current.Name -like "*$TitleSubstring*") {
                $window = $child
                break
            }
        } catch {
        }
    }

    if ($null -eq $window) {
        Set-Content -Path $Out -Value "window not found: $TitleSubstring (pid=$($process.Id))" -Encoding UTF8
        Write-Output "elements=0"
        exit 1
    }

    $all = $window.FindAll(
        [System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    $lines = foreach ($element in $all) {
        try {
            "{0} | name={1} | id={2}" -f $element.Current.ControlType.ProgrammaticName, $element.Current.Name, $element.Current.AutomationId
        } catch {
            "unknown | name=<error> | id=<error>"
        }
    }
    Set-Content -Path $Out -Value $lines -Encoding UTF8
    Write-Output "window=$($window.Current.Name) elements=$($all.Count)"
} finally {
    if (-not $process.HasExited) {
        if ($process.CloseMainWindow()) {
            $null = $process.WaitForExit(3000)
        }
        if (-not $process.HasExited) {
            Stop-Process -Id $process.Id -Force
        }
    }
}
