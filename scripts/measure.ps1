<#
.SYNOPSIS
Measures mochi.exe against the footprint budgets: idle memory, idle processor use, program size and start time.

.DESCRIPTION
Builds the release binary, starts it with the given arguments, waits for its "ready" line, lets it settle, then
samples private working set (the number Task Manager shows as "Memory") and average processor use while idle.
Exits with code 1 when a budget is broken. Works in Windows PowerShell 5.1 and PowerShell 7.

.EXAMPLE
scripts/measure.ps1
Measures the shell with mochi.toml as it is (the Bar and the Blob by default) against the Phase 0 limit of 25 MB.

.EXAMPLE
scripts/measure.ps1 -Arguments @('--config', 'C:\empty.toml') -MemoryBudgetMB 45 -Record
Measures the shell with every default and appends the result to docs/footprint.md.
#>
param(
    # Role and options passed to mochi.exe; the default runs the shell.
    [string[]]$Arguments = @(),
    [int]$SettleSeconds = 5,
    [int]$SampleSeconds = 30,
    # Phase 0 gate. From phase 1 the limit is 45 MB (default Flavour) or 80 MB (everything on).
    [double]$MemoryBudgetMB = 25,
    [double]$ProcessorBudgetPercent = 0.1,
    [double]$SizeBudgetMB = 10,
    [switch]$NoBuild,
    # Append the result to docs/footprint.md.
    [switch]$Record
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\release\mochi.exe'

if (-not $NoBuild) {
    cargo build --release --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
if (-not (Test-Path $exe)) { throw "$exe not found; build it or drop -NoBuild" }

$log = [System.IO.Path]::GetTempFileName()
$start = @{ FilePath = $exe; RedirectStandardOutput = $log; PassThru = $true; WindowStyle = 'Hidden' }
if ($Arguments.Count -gt 0) { $start.ArgumentList = $Arguments }
$process = Start-Process @start

try {
    $startupMs = $null
    $deadline = (Get-Date).AddSeconds(15)
    while ($null -eq $startupMs) {
        if ($process.HasExited) { throw "mochi.exe exited early with code $($process.ExitCode): $(Get-Content $log -Raw)" }
        if ((Get-Date) -gt $deadline) { throw 'mochi.exe did not report ready within 15 s' }
        $text = Get-Content $log -Raw -ErrorAction SilentlyContinue
        if ($text -match 'ready startup_ms=(\d+)') { $startupMs = [int]$Matches[1] } else { Start-Sleep -Milliseconds 50 }
    }

    Start-Sleep -Seconds $SettleSeconds
    $cores = [Environment]::ProcessorCount
    $process.Refresh()
    $cpuBefore = $process.TotalProcessorTime
    $clock = [System.Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Seconds $SampleSeconds
    $process.Refresh()
    $cpuPercent = ($process.TotalProcessorTime - $cpuBefore).TotalMilliseconds / $clock.Elapsed.TotalMilliseconds / $cores * 100
    # Not localised, unlike Get-Counter's counter names.
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($process.Id)"
    $memoryMB = $perf.WorkingSetPrivate / 1MB
    $sizeMB = (Get-Item $exe).Length / 1MB
} finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    Remove-Item $log -ErrorAction SilentlyContinue
}

$rows = @(
    [pscustomobject]@{ Measure = 'Memory, idle (private working set)'; Value = '{0:N1} MB' -f $memoryMB; Budget = "$MemoryBudgetMB MB"; OK = $memoryMB -le $MemoryBudgetMB }
    [pscustomobject]@{ Measure = 'Processor, idle average'; Value = '{0:N3} %' -f $cpuPercent; Budget = "$ProcessorBudgetPercent %"; OK = $cpuPercent -le $ProcessorBudgetPercent }
    [pscustomobject]@{ Measure = 'Program size'; Value = '{0:N2} MB' -f $sizeMB; Budget = "$SizeBudgetMB MB"; OK = $sizeMB -le $SizeBudgetMB }
    [pscustomobject]@{ Measure = 'Start to first frame'; Value = "$startupMs ms"; Budget = '-'; OK = $true }
)
$label = if ($Arguments.Count -gt 0) { $Arguments -join ' ' } else { 'shell' }
Write-Host "mochi.exe $label - ${SampleSeconds}s idle sample on $cores logical processors"
$rows | Format-Table -AutoSize | Out-String | Write-Host

if ($Record) {
    $commit = (git -C $root rev-parse --short HEAD 2>$null)
    if (git -C $root status --porcelain 2>$null) { $commit = "$commit-dirty" }
    $line = '| {0} | {1} | `{2}` | {3:N1} MB | {4:N3} % | {5:N2} MB | {6} ms |' -f `
        (Get-Date -Format 'yyyy-MM-dd'), $commit, $label, $memoryMB, $cpuPercent, $sizeMB, $startupMs
    Add-Content -Path (Join-Path $root 'docs\footprint.md') -Value $line -Encoding UTF8
    Write-Host "Recorded in docs/footprint.md"
}

if ($rows | Where-Object { -not $_.OK }) {
    Write-Host 'Budget broken.' -ForegroundColor Red
    exit 1
}
