param(
    [Parameter(Mandatory = $true)][string]$Bin,
    [int]$Seconds = 60,
    [int]$Warmup = 5,
    [double]$MaxCpuPercent = 2.0,
    [double]$MaxRssMb = 180.0
)

$process = Start-Process -FilePath $Bin -PassThru
try {
    Start-Sleep -Seconds $Warmup
    $process.Refresh()
    if ($process.HasExited) {
        "idle status=exited code={0}" -f $process.ExitCode
        exit 1
    }

    $startCpu = $process.TotalProcessorTime
    $startRss = $process.WorkingSet64
    $startWall = Get-Date
    Start-Sleep -Seconds $Seconds

    $process.Refresh()
    if ($process.HasExited) {
        "idle status=exited code={0}" -f $process.ExitCode
        exit 1
    }

    $elapsed = ((Get-Date) - $startWall).TotalSeconds
    $cpu = (($process.TotalProcessorTime - $startCpu).TotalSeconds / $elapsed) * 100
    $startRssMb = $startRss / 1MB
    $endRssMb = $process.WorkingSet64 / 1MB
    "idle status=running seconds={0:N1} cpu_percent={1:N3} rss_start_mb={2:N1} rss_end_mb={3:N1} budget_cpu={4:N1} budget_rss={5:N1}" -f $elapsed, $cpu, $startRssMb, $endRssMb, $MaxCpuPercent, $MaxRssMb

    if ($cpu -gt $MaxCpuPercent -or $endRssMb -gt $MaxRssMb) {
        Write-Error "Idle budget exceeded (cpu=$cpu%, rss=${endRssMb}MB)"
        exit 2
    }
    exit 0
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
