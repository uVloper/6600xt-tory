# Experimental combined Stage 1-4 profile; no extra graphics reductions.
param(
    [Parameter(Mandatory)][string]$Exe,
    [switch]$Baseline, # disables experimental switches, not a pristine build
    [switch]$FrameProbe,
    [hashtable]$More = @{}
)
$ErrorActionPreference = 'Stop'
$settings = @{
    VICTORY_PAGE_POOL_FILE = '1'
    VICTORY_L1_BUDGET_MIB = '4350'
    VICTORY_SWEEP = '1'
    VICTORY_PORT_JOURNAL_LITE = '1'
    VICTORY_PORT_GUARD_LITE = '1'
    VICTORY_ALIAS_RUNS = '1'
    VICTORY_SHARED_WINDOW_LOOKUP = '1'
    VICTORY_WINDOW_KB = '4096'
    VICTORY_WINDOW_TAILS = '0'
    VICTORY_ADAPTIVE_SNAPSHOTS = '1'
    VICTORY_AHEAD_INDEX = '1'
    VICTORY_BOUNDED_TEXTURE_ORDER = '1'
    VICTORY_SHARDED_JOURNAL = '1'
    VICTORY_GUARD_REST_FAST = '1'
    VICTORY_ORDERED_SNAPSHOTS = '1'
    VICTORY_RELAY_SCAN = '1'
    VICTORY_QUEUE_HEAD_INDEX = '1'
    VICTORY_SKIP_EMPTY_REMAPS = '1'
    VICTORY_REUSE_IDENTICAL_VIEW = '1'
    VICTORY_TEXTURE_JOB_INDEX = '1'
    RUST_BACKTRACE = '1'
    VICTORY_SKIP_BROKEN_LISTS = '1'
    VICTORY_D3D12_HEAP_LIVE = '1'
    VICTORY_ALLOCATOR_TRIM = '1'
    VICTORY_ALLOCATOR_TRIM_S = '30'
}
if ($Baseline) {
    foreach ($key in @('VICTORY_PORT_JOURNAL_LITE','VICTORY_PORT_GUARD_LITE','VICTORY_ALIAS_RUNS','VICTORY_SHARED_WINDOW_LOOKUP','VICTORY_WINDOW_TAILS','VICTORY_ADAPTIVE_SNAPSHOTS','VICTORY_AHEAD_INDEX','VICTORY_BOUNDED_TEXTURE_ORDER','VICTORY_SHARDED_JOURNAL','VICTORY_GUARD_REST_FAST','VICTORY_ORDERED_SNAPSHOTS','VICTORY_RELAY_SCAN','VICTORY_QUEUE_HEAD_INDEX','VICTORY_SKIP_EMPTY_REMAPS','VICTORY_REUSE_IDENTICAL_VIEW','VICTORY_TEXTURE_JOB_INDEX')) {
        $settings[$key] = '0'
    }
    $settings.VICTORY_WINDOW_KB = '4096'
}
foreach ($key in $More.Keys) { $settings[$key] = $More[$key] }
if (-not $env:VICTORY_CACHE_DIR) {
    $env:VICTORY_CACHE_DIR = Join-Path $env:LOCALAPPDATA 'VIctory\cache-play2'
}
$program = Join-Path $PSScriptRoot '..\target\diag\victory.exe'
if (-not (Test-Path -LiteralPath $program)) { throw 'Compile the diag executable first.' }
Get-FileHash -LiteralPath $program
$settings.GetEnumerator() | Sort-Object Name | Format-Table -AutoSize | Out-Host
if ($FrameProbe) {
    & (Join-Path $PSScriptRoot 'play-s.ps1') -Exe $Exe -ProbeExe $program -Capture -More $settings
} else {
    & (Join-Path $PSScriptRoot 'play-s.ps1') -Exe $Exe -Capture -More $settings
}
