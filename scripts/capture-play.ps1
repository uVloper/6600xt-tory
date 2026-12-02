param(
    [Parameter(Mandatory)][string]$Program,
    [Parameter(Mandatory)][string[]]$Arguments,
    [switch]$FrameProbe
)

$ErrorActionPreference = 'Stop'
if (-not ('VictoryBenchMemory' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'CommitMemory.cs')
}

$logs = Join-Path $env:LOCALAPPDATA 'VIctory\logs\series-s'
$runName = '{0}-{1}' -f (Get-Date -Format 'yyyyMMdd-HHmmss-fff'), ([guid]::NewGuid().ToString('N').Substring(0, 8))
$run = (New-Item -ItemType Directory -Path (Join-Path $logs $runName)).FullName
Write-Host "Logs: $run"

$csv = [IO.StreamWriter]::new((Join-Path $run 'memory.csv'))
$csv.AutoFlush = $true
$csv.WriteLine('utc,elapsed_ms,commit_bytes,commit_limit_bytes,physical_available_bytes,private_bytes,working_set_bytes')
$clock = [Diagnostics.Stopwatch]::StartNew()
$process = $null
$previousProbe = $env:VICTORY_FRAME_PROBE

function Write-Sample([Nullable[long]]$PrivateBytes, [Nullable[long]]$WorkingSetBytes) {
    $memory = [VictoryBenchMemory]::Read()
    $csv.WriteLine(('{0:o},{1},{2},{3},{4},{5},{6}' -f [DateTimeOffset]::UtcNow, $clock.ElapsedMilliseconds,
        $memory[0], $memory[1], $memory[2], $PrivateBytes, $WorkingSetBytes))
}

try {
    if ($FrameProbe) {
        $env:VICTORY_FRAME_PROBE = Join-Path $run 'frame-probe.csv'
    }
    # Record the effective environment after play-s merges the profiles.
    Get-ChildItem Env: | Where-Object { $_.Name -match "^(VICTORY|MIMALLOC)_" -or $_.Name -eq "RUST_BACKTRACE" } |
        Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" } |
        Set-Content -LiteralPath (Join-Path $run "effective-settings.txt") -Encoding UTF8
    Write-Sample
    $started = [DateTimeOffset]::UtcNow
    $process = Start-Process -FilePath $Program -ArgumentList $Arguments -NoNewWindow -PassThru `
        -WorkingDirectory $PWD.Path -RedirectStandardOutput (Join-Path $run 'stdout.log') `
        -RedirectStandardError (Join-Path $run 'stderr.log')
    $null = $process.Handle
    while (-not $process.WaitForExit(1000)) {
        $process.Refresh()
        try {
            $private = $process.PrivateMemorySize64
            $working = $process.WorkingSet64
        } catch [InvalidOperationException] {
            if (-not $process.HasExited) { throw }
            break
        }
        Write-Sample $private $working
    }
    $process.WaitForExit()
    $code = $process.ExitCode
    [ordered]@{
        pid = $process.Id
        started_utc = $started.ToString('o')
        ended_utc = ([DateTimeOffset]$process.ExitTime).ToUniversalTime().ToString('o')
        exit_code = $code
        exit_code_hex = '0x{0:X8}' -f $code
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $run 'result.json') -Encoding UTF8
    Write-Sample
} finally {
    if ($FrameProbe) {
        $env:VICTORY_FRAME_PROBE = $previousProbe
    }
    $csv.Dispose()
    if ($process) { $process.Dispose() }
}
exit $code
