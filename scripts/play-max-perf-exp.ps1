# One variable at a time on top of play-max-perf.ps1. Compare each run's
# memory line (windows, command lists created/alive) with the baseline run.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][ValidateSet('baseline','grid1024','grid1024-sticky','grid256','inplace-probe','inplace1','legacy-memory','gpuro')][string]$Profile,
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
    # Declared GPU writes to memory the title asked as GPU read-only are not snapshotted nor copied back.
    'gpuro'         { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_GPURO_SPLIT = '1' } }
    # The memory changes of this branch turned off, for an A/B on the same build.
    'legacy-memory' { @{ VICTORY_WINDOW_KB = '4096'; VICTORY_WINDOW_TAILS = '0'; VICTORY_STAGING_RELEASE = '0'; VICTORY_BUFFER_SWEEP = '0'; VICTORY_FREED_WINDOWS = '0'; VICTORY_SHOWN_COPY = '0'; VICTORY_SKIP_BROKEN_LISTS = '0'; VICTORY_SHARED_GUARD = '0'; VICTORY_SNAPSHOT_COMMIT_ALL = '1' } }
}
Write-Host "Profile: $Profile"
$args2 = @{ Exe = $Exe; More = $more }
if ($FrameProbe) { $args2.FrameProbe = $true }
& (Join-Path $PSScriptRoot 'play-max-perf.ps1') @args2
