# Fast daily-iteration launcher for Nexa apps (Windows PowerShell).
# Uses the `dev-fast` Cargo profile with minimal debuginfo and incremental builds.
param(
    [string]$Package = "nexa-mail",
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$AppArgs
)

$ErrorActionPreference = "Stop"

if ($AppArgs -and $AppArgs.Count -gt 0) {
    & cargo run --profile dev-fast -p $Package -- @AppArgs
} else {
    & cargo run --profile dev-fast -p $Package
}
exit $LASTEXITCODE
