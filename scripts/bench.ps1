param(
    [Parameter(Mandatory)][ValidatePattern('^[a-zA-Z0-9._-]+$')][string]$Build,
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$WarmCache,
    [Parameter(Mandatory)][string]$GameDir,
    [string]$OutputDir,
    [ValidateSet(3300,3800,4350,4800)][int]$L1BudgetMiB,
    [switch]$StopAtMeasurement,
    [switch]$InteractiveProbe,
    [switch]$ThreadCpu,
    [ValidateSet(32,64)][int]$InFlightLists = 32
)

$ErrorActionPreference = 'Stop'
[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (!$OutputDir) { $OutputDir = Join-Path $repo 'target\rx6600-bench' }
$OutputDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDir)
$run = "$Build-$(Get-Date -Format 'yyyyMMdd-HHmmss-fff')-$([Guid]::NewGuid().ToString('N').Substring(0,8))"
$runDir = Join-Path $OutputDir $run
$cachePath = Join-Path (Join-Path $env:LOCALAPPDATA 'VIctory') "bench-$run"
$results = Join-Path $OutputDir 'results.tsv'
$header = "build`tto_3d_s`t3d_s`tpeak_commit_mib`tpeak_commit_pct`tpeak_private_mib`tmedian_fps`tpages_input_avg_s`tavg_dropped_per_frame`treason`tinitial_commit_mib`tinitial_free_ram_mib`tcommit_growth_mib`tlog_errors`trun`tcommit_30s_mib`tcommit_50s_mib`tcommit_60s_mib`tcommit_3d_plus20s_mib`tload_slope_30_to_60_mib_s`tdelta_commit_30s_mib`tdelta_commit_50s_mib`tdelta_commit_60s_mib`tdelta_commit_3d_plus20s_mib`tfps_3d_first20s`tevictions_per_second`tcommit_end_mib`tcommit_growth_after_3d_plus20s_mib"
if ($ThreadCpu) {
    if (!$InteractiveProbe) { throw '-ThreadCpu requires -InteractiveProbe.' }
    Add-Type -Path (Join-Path $PSScriptRoot 'ThreadCpu.cs')
}
$threadCollector = $null
$mutex = [Threading.Mutex]::new($false, 'Local\VictoryRx6600Regression')
$owns = $false
$process = $null
$telemetry = $null
$frames = $null
$errorsLog = $null
$original = @{}
$environmentChanged = $false
$fps = [Collections.Generic.List[double]]::new()
$paging = [Collections.Generic.List[double]]::new()
$dropped = [Collections.Generic.List[double]]::new()
$windowFPS = [Collections.Generic.List[double]]::new()
$evictions = 0L
$commitTimes = [Collections.Generic.List[double]]::new()
$commitMiB = [Collections.Generic.List[double]]::new()
$framePattern = [regex]'(?<stamp>\d{4}-\d\d-\d\dT[\d:.]+Z).*?(?<fps>\d+(?:\.\d+)?) fps, [\d.]+ ms/frame \((?<cpu>[\d.]+) preparing: .*?; (?<gpu>[\d.]+) on the GPU; .*?\), (?<draws>\d+) draws/frame, dropped (?<drop>\d+) without a host pipeline'
$errorPattern = [regex]'(?i)\bERROR\b|0x8007000e|out of memory|memory allocation of [0-9]+ bytes failed|device (removed|hung)|panicked|fatal error|disk full|0x80070070|not enough space on (the )?disk'
$oomPattern = [regex]'(?i)0x8007000e|out of memory|memory allocation of [0-9]+ bytes failed'
$diskFullPattern = [regex]'(?i)0x80070070|disk full|not enough space on (the )?disk'
$logErrorCount = 0
$oom = $false
$diskFull = $false
$deviceLost = $false
$offset = 0L
$fragment = ''
$first3D = $null
$last3D = $null
$peak = 0.0
$peakPercent = 0.0
$privatePeak = 0.0
$recorded = $false
$clock = [Diagnostics.Stopwatch]::new()

$settings = @{
    VICTORY_CACHE_DIR = $cachePath
    VICTORY_D3D12_DEBUG = '1'
    VICTORY_LOG = 'info'
    VICTORY_LEVELS_ON_DEMAND = '1'
    VICTORY_RELAY = '2'
    VICTORY_LATE_WAIT = '3'
    VICTORY_ASYNC_SUBMIT = '0'
    VICTORY_THIN = '0'
    VICTORY_JOIN_PARTS = '4'
    VICTORY_UPLOAD_AHEAD = '0'
    VICTORY_TEXTURE_CATCHUP = '0'
    VICTORY_TEXTURE_BUDGET_MB = '2048'
    VICTORY_TEXTURE_STAGE_MB = '16'
    VICTORY_TEXTURE_KEEP = '0'
    VICTORY_TEXTURE_NO_WAIT = '0'
    VICTORY_RELAY_COPY = '1'
    VICTORY_UNDER_WIDE = '0'
    VICTORY_LAND_ECHO = '0'
    VICTORY_SHOW_AFTER = '1'
    VICTORY_AMBIENT = '0.8'
    VICTORY_AMBIENT_AIR = '1.5'
    VICTORY_BVH_BUILDER = '0'
    VICTORY_ACTIVATE_RAYS = '0'
    VICTORY_RT_RESOLVE = '0'
    VICTORY_CARD_ROOM_FOR_BUFFERS = '0'
    VICTORY_LATE_WAIT_LISTS = [string]$InFlightLists
    VICTORY_BURY_LAG = '2'
    VICTORY_INDIRECT_BATCH = '2'
}
if (!$InteractiveProbe) { $settings.VICTORY_KEYS = '20-21:Enter' }
$settings.VICTORY_PAGE_POOL_FILE = '1'
Add-Type @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class VictoryBenchMemory
{
    [StructLayout(LayoutKind.Sequential)]
    private struct PerformanceInfo
    {
        public uint Size;
        public UIntPtr CommitTotal, CommitLimit, CommitPeak, PhysicalTotal,
            PhysicalAvailable, SystemCache, KernelTotal, KernelPaged, KernelNonpaged, PageSize;
        public uint HandleCount, ProcessCount, ThreadCount;
    }

    [DllImport("psapi.dll", SetLastError = true)]
    private static extern bool GetPerformanceInfo(out PerformanceInfo info, uint size);

    public static ulong[] Read()
    {
        PerformanceInfo info;
        if (!GetPerformanceInfo(out info, (uint)Marshal.SizeOf(typeof(PerformanceInfo))))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        ulong page = info.PageSize.ToUInt64();
        return new ulong[] { info.CommitTotal.ToUInt64() * page,
            info.CommitLimit.ToUInt64() * page, info.PhysicalAvailable.ToUInt64() * page };
    }
}
'@

function Get-CommitAt([double]$Seconds) {
    $i = $commitTimes.BinarySearch($Seconds)
    if ($i -ge 0) { return $commitMiB[$i] }
    $after = -bnot $i
    if ($after -lt 1 -or $after -ge $commitTimes.Count) { return }
    $before = $after - 1
    $span = $commitTimes[$after] - $commitTimes[$before]
    if ($span -gt 5) { return }
    $fraction = ($Seconds - $commitTimes[$before]) / $span
    return $commitMiB[$before] + ($commitMiB[$after] - $commitMiB[$before]) * $fraction
}

function Save-Processes([string]$Path) {
    Get-Process | Sort-Object PrivateMemorySize64 -Descending |
        Select-Object -First 10 Name,Id,PrivateMemorySize64,WorkingSet64 |
        Export-Csv -LiteralPath $Path -NoTypeInformation
}

function Get-Median($Values) {
    if (!$Values.Count) { return }
    $sorted = $Values.ToArray()
    [Array]::Sort($sorted)
    return ($sorted[[int][math]::Floor(($sorted.Length - 1) / 2)] +
        $sorted[[int][math]::Floor($sorted.Length / 2)]) / 2
}

function Save-Result([string]$Line) {
    if (!(Test-Path -LiteralPath $results)) { Set-Content -LiteralPath $results -Value $header -Encoding UTF8 }
    Add-Content -LiteralPath $results -Value $Line -Encoding UTF8
    Write-Output $Line
}

try {
    try { $owns = $mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $owns = $true }
    if (!$owns -or (Get-Process -Name victory -ErrorAction SilentlyContinue)) { throw 'VIctory is already running.' }
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
    if (Test-Path -LiteralPath (Join-Path $OutputDir 'STOP.txt')) { throw 'STOP.txt exists.' }
    if ((Test-Path -LiteralPath $results) -and ((Get-Content -LiteralPath $results -TotalCount 1) -ne $header)) {
        throw 'results.tsv does not have the current benchmark columns.'
    }
    New-Item -ItemType Directory -Path $runDir | Out-Null
    $exe = (Resolve-Path -LiteralPath $Executable).Path
    $game = (Resolve-Path -LiteralPath (Join-Path $GameDir 'game_scarlett_master.exe')).Path
    $seed = (Resolve-Path -LiteralPath $WarmCache).Path
    foreach ($dll in @('dxcompiler.dll', 'dxil.dll')) {
        if (!(Test-Path -LiteralPath (Join-Path (Split-Path $exe) $dll))) { throw "$dll missing next to the executable." }
    }
    Get-ChildItem Env:VICTORY_* | ForEach-Object { $original[$_.Name] = $_.Value }
    $environmentChanged = $true
    Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item -LiteralPath ('Env:' + $_.Name) }
    $settings.VICTORY_D3D12_HEAP_STATS = Join-Path $runDir 'd3d12-heaps.csv'
    if ($L1BudgetMiB) { $settings.VICTORY_L1_BUDGET_MIB = [string]$L1BudgetMiB }
    if ($InteractiveProbe) { $settings.VICTORY_FRAME_PROBE = Join-Path $runDir 'frame-probe.csv' }
    foreach ($key in $settings.Keys) { Set-Item -LiteralPath ('Env:' + $key) -Value $settings[$key] }
    $stdout = Join-Path $runDir 'stdout.log'
    $stderr = Join-Path $runDir 'stderr.log'
    $telemetry = [IO.StreamWriter]::new((Join-Path $runDir 'memory.csv'))
    $frames = [IO.StreamWriter]::new((Join-Path $runDir 'frames.csv'))
    $errorsLog = [IO.StreamWriter]::new((Join-Path $runDir 'errors.log'))
    $telemetry.AutoFlush = $true
    $frames.AutoFlush = $true
    $errorsLog.AutoFlush = $true
    $telemetry.WriteLine('elapsed_s,total_bytes,limit_bytes,private_bytes,working_set_bytes,free_ram_bytes,under_768_mib,pages_input_s,page_faults_s')
    $frames.WriteLine('elapsed_s,fps,cpu_preparing_ms,gpu_ms,draws_per_frame,dropped_per_frame')
    $admissionClock = [Diagnostics.Stopwatch]::StartNew()
    $cacheCopied = $false
    do {
        $launchMemory = [VictoryBenchMemory]::Read()
        if ($launchMemory[0] -le (21000 * 1MB)) {
            if ($cacheCopied) {
                $m = Get-CimInstance Win32_PerfRawData_PerfOS_Memory
                Save-Processes (Join-Path $runDir 'processes.csv')
                $launchMemory = [VictoryBenchMemory]::Read()
                if ($launchMemory[0] -le (21000 * 1MB)) { break }
            } else {
                & "$env:WINDIR\System32\robocopy.exe" $seed $cachePath /E /R:1 /W:1 /NFL /NDL /NJH /NJS /NP > (Join-Path $runDir 'cache-copy.log')
                if ($LASTEXITCODE -ge 8) { throw "Cache copy failed ($LASTEXITCODE)." }
                $cacheCopied = $true
                continue
            }
        }
        $attempt = [int]$admissionClock.Elapsed.TotalSeconds
        Save-Processes (Join-Path $runDir "processes-refused-${attempt}s.csv")
        if ($admissionClock.Elapsed.TotalSeconds -ge 300) {
            Save-Result (("{0}`t`t`t`t`t`t`t`t`tnao_admitida`t{1:F2}`t{2:F2}`t`t0`t{3}" -f $Build,($launchMemory[0]/1MB),($launchMemory[2]/1MB),$run) + ("`t" * 13))
            $recorded = $true
            return
        }
        Start-Sleep -Seconds ([int][math]::Ceiling([math]::Min(60,300-$admissionClock.Elapsed.TotalSeconds)))
    } while ($true)
    $initialCommit = $launchMemory[0] / 1MB
    $initialFreeRam = $launchMemory[2] / 1MB
    $telemetry.WriteLine(('0.000,{0},{1},0,0,{2},{3},,' -f $launchMemory[0],$launchMemory[1],$launchMemory[2],([int]($launchMemory[2] -lt 768MB))))
    $commitTimes.Add(0.0)
    $commitMiB.Add($initialCommit)
    $peak = $initialCommit
    $peakPercent = 100 * $launchMemory[0] / $launchMemory[1]
    $launched = [DateTimeOffset]::UtcNow
    $clock.Start()
    $process = Start-Process -FilePath $exe -ArgumentList @('run', ('"' + $game + '"'), '--console', 'series-s', '--execute') `
        -WorkingDirectory $repo -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
    $null = $process.Handle
    $probeStart = $null
    $probeEnd = $null
    if ($ThreadCpu) {
        $threadCollector = [VictoryThreadCpu]::new($process, (Join-Path $runDir 'thread-cpu.csv'), $true)
    }
    $nextThreadSample = 0.0
    $probeGo = Join-Path $runDir 'start-probe'
    if ($InteractiveProbe) { $process.Id | Set-Content -LiteralPath (Join-Path $runDir 'pid.txt') }
    $nextCounters = 5.0
    $reason = $null
    do {
        $elapsed = $clock.Elapsed.TotalSeconds
        if ($InteractiveProbe -and $null -eq $probeStart -and (Test-Path -LiteralPath $probeGo)) {
            $probeStart = $elapsed
            $probeTicks = [Diagnostics.Stopwatch]::GetTimestamp()
            $probeEnd = $probeTicks + 180 * [Diagnostics.Stopwatch]::Frequency
            $nextThreadSample = $elapsed
            [ordered]@{ start_qpc = $probeTicks; end_qpc = $probeEnd; start_elapsed_s = $probeStart
                        start_filetime = [DateTime]::UtcNow.ToFileTimeUtc()
                        qpc_frequency = [Diagnostics.Stopwatch]::Frequency
                        logical_processors = [Environment]::ProcessorCount } |
                ConvertTo-Json | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $runDir 'probe-window.json')
        }
        if ($threadCollector -and $elapsed -ge $nextThreadSample) {
            $threadCollector.Sample()
            $nextThreadSample = $elapsed + 1
        }
        $memory = [VictoryBenchMemory]::Read()
        $process.Refresh()
        $privateBytes = $workingBytes = $null
        if (!$process.HasExited) {
            try {
                $privateBytes = $process.PrivateMemorySize64
                $workingBytes = $process.WorkingSet64
                $privatePeak = [math]::Max($privatePeak, $privateBytes / 1MB)
            } catch [InvalidOperationException] { if (!$process.HasExited) { throw } }
            $commitTimes.Add($elapsed)
            $commitMiB.Add($memory[0] / 1MB)
            $peak = [math]::Max($peak, $memory[0] / 1MB)
            $peakPercent = [math]::Max($peakPercent, 100 * $memory[0] / $memory[1])
        }
        $log = [IO.File]::Open($stderr, 'Open', 'Read', 'ReadWrite')
        try {
            $log.Position = $offset
            $buffer = [byte[]]::new([int][math]::Min(4194304, $log.Length - $offset))
            $count = $log.Read($buffer, 0, $buffer.Length)
            $offset += $count
        } finally { $log.Dispose() }
        $lines = ($fragment + [Text.Encoding]::UTF8.GetString($buffer, 0, $count)).Split("`n")
        $fragment = $lines[-1]
        for ($i = 0; $i -lt $lines.Count - 1; $i++) {
            $line = $lines[$i]
            if ($errorPattern.IsMatch($line)) {
                $errorsLog.WriteLine($line.TrimEnd("`r"))
                $logErrorCount++
                $oom = $oom -or $oomPattern.IsMatch($line)
                $diskFull = $diskFull -or $diskFullPattern.IsMatch($line)
                $deviceLost = $deviceLost -or ($line -match 'device (removed|hung)')
            }
            if ($line -cmatch 'l1_budget_evictions=(\d+)') { $evictions += [long]$Matches[1] }
            if (!$line.Contains(' draws/frame,')) { continue }
            $match = $framePattern.Match($line)
            if (!$match.Success) { continue }
            $draws = [int]$match.Groups['draws'].Value
            $t = ([DateTimeOffset]::Parse($match.Groups['stamp'].Value) - $launched).TotalSeconds
            $f = [double]$match.Groups['fps'].Value
            $drop = [double]$match.Groups['drop'].Value
            $frames.WriteLine(('{0:F3},{1},{2},{3},{4},{5}' -f $t,$f,$match.Groups['cpu'].Value,$match.Groups['gpu'].Value,$draws,$drop))
            if ($draws -ge 100) {
                if ($null -eq $first3D) { $first3D = $t }
                $last3D = $t
                if (!$InteractiveProbe -or ($null -ne $probeStart -and $t -ge $probeStart -and $t -le $probeStart + 180)) {
                    $fps.Add($f)
                    if ($t -le $first3D + 20) { $windowFPS.Add($f) }
                    $dropped.Add($drop)
                }
            }
        }
        $pageInput = $faults = $null
        if ($elapsed -ge $nextCounters) {
            $n = Get-CimInstance Win32_PerfRawData_PerfOS_Memory
            $span = ([double]$n.Timestamp_PerfTime - [double]$m.Timestamp_PerfTime) / [double]$n.Frequency_PerfTime
            if ($span -gt 0) {
                $pageInput = ([double]$n.PagesInputPersec - [double]$m.PagesInputPersec) / $span
                $faults = ([double]$n.PageFaultsPersec - [double]$m.PageFaultsPersec) / $span
                if ($null -ne $last3D -and ($elapsed - $last3D) -lt 15 -and $pageInput -ge 0) { $paging.Add($pageInput) }
            }
            $m = $n
            $nextCounters = $elapsed + 5.0
        }
        $telemetry.WriteLine(('{0:F3},{1},{2},{3},{4},{5},{6},{7:F2},{8:F2}' -f $elapsed,$memory[0],$memory[1],$privateBytes,$workingBytes,$memory[2],([int]($memory[2] -lt 768MB)),$pageInput,$faults))
        if ($diskFull) { throw 'The game log reported disk full.' }
        if ($process.HasExited -and $offset -ge (Get-Item -LiteralPath $stderr).Length) {
            $reason = "exit_$($process.ExitCode)"
            if ($null -eq $first3D) { $reason = "descartado_before_3d_$reason" }
        } elseif ($InteractiveProbe) {
            if ($null -ne $probeEnd -and [Diagnostics.Stopwatch]::GetTimestamp() -ge $probeEnd) {
                $reason = 'interactive_probe_180s'
            } elseif ($null -eq $probeStart -and $elapsed -ge 600) {
                $reason = 'interactive_probe_not_started'
            }
        } elseif ($null -eq $first3D -and $elapsed -ge 180) {
            $reason = 'descartado_startup_timeout'
        } elseif ($StopAtMeasurement -and $null -ne $first3D -and
            $elapsed -gt [math]::Max(60, $first3D + 20) -and $last3D -ge ($first3D + 18)) {
            $reason = 'medida_3d_plus20'
        } elseif ($null -ne $first3D -and $elapsed -ge ($first3D + 600)) {
            $reason = if (($elapsed - $last3D) -le 10) { 'benchmark_timeout_10m_3d' } else { 'benchmark_timeout_3d_interrupted' }
        }
        if (!$reason) { Start-Sleep -Milliseconds 400 }
        elseif ($threadCollector) { $threadCollector.Sample() }
    } until ($reason)
    $seconds3d = if ($reason -eq 'benchmark_timeout_10m_3d') { 600.0 } elseif ($reason -eq 'medida_3d_plus20') { [math]::Max(20.0, $last3D - $first3D) } elseif ($null -ne $first3D) { $last3D - $first3D } else { 0.0 }
    $median = $avgDropped = $avgPages = $null
    if ($fps.Count) {
        $median = Get-Median $fps
        $avgDropped = ($dropped | Measure-Object -Average).Average
    }
    if ($paging.Count) { $avgPages = ($paging | Measure-Object -Average).Average }
    if ($reason -match '^(descartado_before_3d_)?exit_') {
        if ($oom) { $reason += '_oom' }
        elseif ($deviceLost) { $reason += '_gpu_device' }
    }
    $growth = $peak - $initialCommit
    $commit30 = Get-CommitAt 30
    $commit50 = Get-CommitAt 50
    $commit60 = Get-CommitAt 60
    $commit3D20 = if ($null -ne $first3D) { Get-CommitAt ($first3D + 20) }
    $loadingSlope = if ($null -ne $commit30 -and $null -ne $commit60) { ($commit60 - $commit30) / 30 }
    if ($null -eq $commit30 -or $null -eq $commit50 -or $null -eq $commit60 -or $null -eq $commit3D20) {
        $reason = "sem_ponto_de_medida_$reason"
    }
    $delta30 = if ($null -ne $commit30) { $commit30 - $initialCommit }
    $delta50 = if ($null -ne $commit50) { $commit50 - $initialCommit }
    $delta60 = if ($null -ne $commit60) { $commit60 - $initialCommit }
    $delta3D20 = if ($null -ne $commit3D20) { $commit3D20 - $initialCommit }
    $fps20 = Get-Median $windowFPS
    $evictionRate = if ($L1BudgetMiB -and $elapsed -gt 0) { $evictions / $elapsed }
    $commitEnd = $commitMiB[$commitMiB.Count - 1]
    $growthAfter3D20 = if ($null -ne $commit3D20) { $commitEnd - $commit3D20 }
    Save-Result ("{0}`t{1:F2}`t{2:F2}`t{3:F2}`t{4:F3}`t{5:F2}`t{6:F2}`t{7:F2}`t{8:F2}`t{9}`t{10:F2}`t{11:F2}`t{12:F2}`t{13}`t{14}`t{15:F2}`t{16:F2}`t{17:F2}`t{18:F2}`t{19:F2}`t{20:F2}`t{21:F2}`t{22:F2}`t{23:F2}`t{24:F2}`t{25:F3}`t{26:F2}`t{27:F2}" -f $Build,$first3D,$seconds3d,$peak,$peakPercent,$privatePeak,$median,$avgPages,$avgDropped,$reason,$initialCommit,$initialFreeRam,$growth,$logErrorCount,$run,$commit30,$commit50,$commit60,$commit3D20,$loadingSlope,$delta30,$delta50,$delta60,$delta3D20,$fps20,$evictionRate,$commitEnd,$growthAfter3D20)
    $recorded = $true
} catch {
    if ($owns -and (Test-Path -LiteralPath $OutputDir)) {
        $stopPath = Join-Path $OutputDir 'STOP.txt'
        if (!(Test-Path -LiteralPath $stopPath)) { "$($_.Exception.Message) See $runDir." | Set-Content -LiteralPath $stopPath }
        if (!$recorded) { Save-Result ($Build + ("`t" * 9) + 'stop_benchmark_error' + ("`t" * 5) + $run + ("`t" * 13)) }
    }
    throw
} finally {
    if ($process -and !$process.HasExited) {
        Stop-Process -InputObject $process -Force
        [void]$process.WaitForExit(5000)
    }
    if ($threadCollector) { $threadCollector.Dispose() }
    if ($frames) { $frames.Dispose() }
    if ($errorsLog) { $errorsLog.Dispose() }
    if ($telemetry) { $telemetry.Dispose() }
    if ($environmentChanged) {
        Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item -LiteralPath ('Env:' + $_.Name) }
        foreach ($key in $original.Keys) { Set-Item -LiteralPath ('Env:' + $key) -Value $original[$key] }
    }
    if ($process) { $process.Dispose() }
    if ($owns) { $mutex.ReleaseMutex() }
    $mutex.Dispose()
}
