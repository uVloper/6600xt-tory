# One variable at a time on top of play-max-perf.ps1. Compare each run's
# memory line (windows, command lists created/alive) with the baseline run.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][ValidateSet('baseline','grid1024','grid1024-sticky','grid256','inplace-probe','inplace1','legacy-memory','list-probe','no-trim','windows-bar')][string]$Profile,
    [switch]$FrameProbe
)
$ErrorActionPreference = 'Stop'
$more = switch ($Profile) {
    'baseline'      { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0' } }
    'grid1024'      { @{ VICTORY_WINDOW_KB = '1024'; VICTORY_WINDOW_TAILS = '1' } }
    'grid1024-sticky' { @{ VICTORY_WINDOW_KB = '1024'; VICTORY_WINDOW_TAILS = '1'; VICTORY_STICKY_WINDOWS = '1' } }
    'grid256'       { @{ VICTORY_WINDOW_KB = '256';  VICTORY_WINDOW_TAILS = '1' } }
    # Probe only: reports what the driver accepts; does not place windows in place.
    'inplace-probe' { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_INPLACE_PROBE = '1' } }
    # Windows over private title memory opened in place (no copy). Experimental.
    'inplace1'      { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_INPLACE_PROBE = '1'; VICTORY_INPLACE = '1' } }
    # Drops the idle host lists at 60, 120 and 180 s and logs what that frees.
    'list-probe'    { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_LIST_MEMORY_PROBE = '1'; VICTORY_ALLOCATOR_TRIM = '0' } }
    # Allocator trim off, everything else as baseline: the A/B for VICTORY_ALLOCATOR_TRIM.
    'no-trim'       { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_ALLOCATOR_TRIM = '0' } }
    # Windows in card memory the CPU writes directly (GPU_UPLOAD heap, needs Resizable BAR):
    # no copy in the PC's memory shared with the card. Falls back to a normal window when unsupported.
    'windows-bar'   { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_WINDOWS_BAR_MB = '1536' } }
    # The memory changes of this branch turned off, for an A/B on the same build.
    'legacy-memory' { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_STAGING_RELEASE = '0'; VICTORY_BUFFER_SWEEP = '0'; VICTORY_FREED_WINDOWS = '0'; VICTORY_SHOWN_COPY = '0'; VICTORY_SKIP_BROKEN_LISTS = '0'; VICTORY_SHARED_GUARD = '0'; VICTORY_SNAPSHOT_COMMIT_ALL = '1'; VICTORY_ALLOCATOR_TRIM = '0' } }
}
Write-Host "Profile: $Profile"
$args2 = @{ Exe = $Exe; More = $more }
if ($FrameProbe) { $args2.FrameProbe = $true }
& (Join-Path $PSScriptRoot 'play-max-perf.ps1') @args2
