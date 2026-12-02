# Architecture validation: one binary, separate runtime profiles.
param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [ValidateSet('baseline','retirement','probes','journal','segment64','descriptors','integrated','performance')]
    [string]$Profile = 'integrated'
)
$ErrorActionPreference = 'Stop'
$more = @{
    VICTORY_SKIP_BROKEN_LISTS = '0'
    VICTORY_BATCH_SNAPSHOT_RETIRE = '0'
    VICTORY_INPLACE = '0'
    VICTORY_INPLACE_PROBE = '0'
    VICTORY_ARCH_FILE_PROBE = '0'
    VICTORY_ARCH_ARENA_PROBE = '0'
    VICTORY_GPU_WRITE_JOURNAL = '0'
    VICTORY_PHYSICAL_SEGMENT_MB = '0'
    VICTORY_BATCH_DESCRIPTOR_RELEASE = '0'
    VICTORY_COALESCE_RESOURCE_RETIRE = '0'
}
if ($Profile -ne 'baseline') { $more.VICTORY_BATCH_SNAPSHOT_RETIRE = '1' }
if ($Profile -in @('descriptors','integrated','performance')) {
    $more.VICTORY_BATCH_DESCRIPTOR_RELEASE = '1'
    $more.VICTORY_COALESCE_RESOURCE_RETIRE = '1'
}
switch ($Profile) {
    'integrated' {
        $more.VICTORY_INPLACE_PROBE = '1'
        $more.VICTORY_ARCH_FILE_PROBE = '1'
        $more.VICTORY_ARCH_ARENA_PROBE = '1'
        $more.VICTORY_GPU_WRITE_JOURNAL = '1'
    }
    'probes' {
        $more.VICTORY_INPLACE_PROBE = '1'
        $more.VICTORY_ARCH_FILE_PROBE = '1'
        $more.VICTORY_ARCH_ARENA_PROBE = '1'
    }
    'journal' { $more.VICTORY_GPU_WRITE_JOURNAL = '1' }
    'segment64' { $more.VICTORY_PHYSICAL_SEGMENT_MB = '64' }
}
Write-Host "Architecture validation profile: $Profile"
& (Join-Path $PSScriptRoot 'play-max-perf.ps1') -Exe $Exe -More $more
