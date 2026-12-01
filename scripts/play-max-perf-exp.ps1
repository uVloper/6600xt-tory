# One variable at a time on top of play-max-perf.ps1. Compare each run's
# memory line (windows, command lists created/alive) with the baseline run.
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][ValidateSet('baseline','grid1024','grid1024-sticky','grid256','inplace-probe')][string]$Profile,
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
}
Write-Host "Profile: $Profile"
$args2 = @{ Exe = $Exe; More = $more }
if ($FrameProbe) { $args2.FrameProbe = $true }
& (Join-Path $PSScriptRoot 'play-max-perf.ps1') @args2
