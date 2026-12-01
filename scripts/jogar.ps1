param([string]$Exe, [switch]$Capturar)

if (-not $Exe) {
    $Exe = Join-Path $env:USERPROFILE 'Downloads\GTA6.Xbox.meudump\game_scarlett_master.exe'
}
$victory = Join-Path $PSScriptRoot '..\target\diag\victory.exe'
foreach ($path in @($Exe, $victory)) {
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "Arquivo ausente: $path"
    }
}

$original = @{}
Get-ChildItem Env:VICTORY_* | ForEach-Object { $original[$_.Name] = $_.Value }
try {
    $env:VICTORY_CACHE_DIR = Join-Path $env:LOCALAPPDATA 'VIctory\cache-play2'
    & (Join-Path $PSScriptRoot 'play-s.ps1') -Exe $Exe -Capture:$Capturar -More @{
        VICTORY_PAGE_POOL_FILE = '1'
        VICTORY_L1_BUDGET_MIB = '4350'
    }
    $code = $LASTEXITCODE
    Write-Host ('VIctory ExitCode={0} (0x{0:X8})' -f $code)
} finally {
    Get-ChildItem Env:VICTORY_* | ForEach-Object { Remove-Item -LiteralPath ('Env:' + $_.Name) }
    foreach ($name in $original.Keys) {
        Set-Item -LiteralPath ('Env:' + $name) -Value $original[$name]
    }
}
exit $code
