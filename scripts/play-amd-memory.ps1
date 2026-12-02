# AMD-derived memory port, based on the Stage 4 performance profile.
# No quality, resolution, frame generation or texture-size changes.
param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [switch]$Control
)
$ErrorActionPreference = 'Stop'
$more = @{
    VICTORY_SKIP_BROKEN_LISTS = '0'
    VICTORY_BATCH_SNAPSHOT_RETIRE = '1'
    VICTORY_BATCH_DESCRIPTOR_RELEASE = '1'
    VICTORY_COALESCE_RESOURCE_RETIRE = '1'
    VICTORY_INPLACE = '0'
    VICTORY_INPLACE_PROBE = '0'
    VICTORY_ARCH_FILE_PROBE = '0'
    VICTORY_ARCH_ARENA_PROBE = '0'
    VICTORY_GPU_WRITE_JOURNAL = '0'
    VICTORY_PHYSICAL_SEGMENT_MB = '0'
    VICTORY_AMD_UPLOAD_REUSE = '1'
    VICTORY_AMD_WINDOW_BUDGET_MB = '96'
    VICTORY_AMD_STALE_TEXTURES = '1'
}
if ($Control) {
    $more.VICTORY_AMD_UPLOAD_REUSE = '0'
    $more.VICTORY_AMD_WINDOW_BUDGET_MB = '0'
    $more.VICTORY_AMD_STALE_TEXTURES = '0'
}
& (Join-Path $PSScriptRoot 'play-max-perf.ps1') -Exe $Exe -More $more
