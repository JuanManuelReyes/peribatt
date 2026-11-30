# Every gate a change must pass before it is done (see AGENTS.md):
# formatting, lints with warnings as errors, and the test suite.
# Usage (from anywhere):  powershell -ExecutionPolicy Bypass -File scripts\check.ps1
Set-Location (Split-Path -Parent $PSScriptRoot)

$steps = @(
    @{ name = 'format';  args = @('fmt', '--all', '--', '--check') },
    @{ name = 'clippy';  args = @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings') },
    @{ name = 'tests';   args = @('test', '--workspace') }
)

foreach ($step in $steps) {
    Write-Host "== $($step.name): cargo $($step.args -join ' ')"
    & cargo @($step.args)
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $($step.name)" -ForegroundColor Red
        exit 1
    }
}
Write-Host 'All checks passed.' -ForegroundColor Green
