# VIctory Stage 4 + AMD memory port. Place this file in the repository's scripts directory.
# Uses the existing play-max-perf -> play-s -> capture-play chain.
# No downloads, elevation, security changes, or game-file modifications.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$repo = Split-Path -Parent $PSScriptRoot
$runner = Join-Path $PSScriptRoot 'play-max-perf.ps1'
$program = Join-Path $repo 'target\diag\victory.exe'
$logRoot = Join-Path $env:LOCALAPPDATA 'VIctory\logs\series-s'
$configRoot = Join-Path $env:LOCALAPPDATA 'VIctory'
$ini = Join-Path $configRoot 'launcher-stage4.json'
$settingsFile = Join-Path $configRoot 'launcher-stage4-last-run.txt'
if (!(Test-Path -LiteralPath $runner) -or !(Test-Path -LiteralPath $program)) {
    [void][Windows.Forms.MessageBox]::Show('Place this script in the scripts folder of the Stage 4 repository and compile target\diag\victory.exe first.','VIctory'); return
}
New-Item -ItemType Directory -Path $configRoot -Force | Out-Null
$lastGame = Join-Path $env:USERPROFILE 'Downloads\GTA6.Xbox.meudump\game_scarlett_master.exe'
if (Test-Path -LiteralPath $ini) {
    try { $saved = Get-Content -LiteralPath $ini -Raw | ConvertFrom-Json; if ($saved.Game) { $lastGame = [string]$saved.Game } } catch { }
}
$f = New-Object Windows.Forms.Form
$f.Text = 'VIctory | RX6600 - Development Launcher'
$f.StartPosition = 'CenterScreen'
$f.ClientSize = New-Object Drawing.Size(700, 585)
$f.FormBorderStyle = 'FixedDialog'
$f.MaximizeBox = $false
$f.BackColor = [Drawing.Color]::FromArgb(22,24,29)
$f.ForeColor = [Drawing.Color]::WhiteSmoke
$f.Font = New-Object Drawing.Font('Segoe UI', 10)
function Label([string]$text,[int]$x,[int]$y,[int]$w=260,[int]$h=24) {
    $a=New-Object Windows.Forms.Label; $a.Text=$text; $a.Location=New-Object Drawing.Point($x,$y); $a.Size=New-Object Drawing.Size($w,$h); $f.Controls.Add($a); return $a
}
function Button([string]$text,[int]$x,[int]$y,[int]$w=115,[int]$h=32) {
    $a=New-Object Windows.Forms.Button; $a.Text=$text; $a.Location=New-Object Drawing.Point($x,$y); $a.Size=New-Object Drawing.Size($w,$h); $a.FlatStyle='Flat'; $a.BackColor=[Drawing.Color]::FromArgb(44,48,57); $f.Controls.Add($a); return $a
}
function Combo([string]$name,[int]$y,[string[]]$items,[int]$index=0) {
    [void](Label $name 24 $y 260)
    $a=New-Object Windows.Forms.ComboBox; $a.DropDownStyle='DropDownList'; $a.Location=New-Object Drawing.Point(287,$y); $a.Size=New-Object Drawing.Size(385,28); $a.BackColor=[Drawing.Color]::FromArgb(44,48,57); $a.ForeColor=[Drawing.Color]::WhiteSmoke; $a.Items.AddRange([object[]]$items); $a.SelectedIndex=$index; $f.Controls.Add($a); return $a
}
function Check([string]$name,[int]$y,[bool]$enabled) {
    $a=New-Object Windows.Forms.CheckBox; $a.Text=$name; $a.Location=New-Object Drawing.Point(24,$y); $a.Size=New-Object Drawing.Size(648,26); $a.Checked=$enabled; $f.Controls.Add($a); return $a
}
$heading=Label 'VIctory' 22 12 420 44
$heading.Font=New-Object Drawing.Font('Segoe UI',25,[Drawing.FontStyle]::Bold)
$heading.ForeColor=[Drawing.Color]::FromArgb(237,67,71)
[void](Label 'Stage 4 | Series S | native rendering | diagnostics build' 24 61 650)
[void](Label 'Game executable' 24 97 180)
$game=New-Object Windows.Forms.TextBox; $game.Location=New-Object Drawing.Point(24,125); $game.Size=New-Object Drawing.Size(552,27); $game.Text=$lastGame; $f.Controls.Add($game)
$browse=Button 'Browse...' 585 123 87 29
$browse.Add_Click({$d=New-Object Windows.Forms.OpenFileDialog; $d.Filter='Game executable (*.exe)|*.exe'; $d.CheckFileExists=$true; if ($d.ShowDialog() -eq [Windows.Forms.DialogResult]::OK) {$game.Text=$d.FileName}; $d.Dispose()})
$profile=Combo 'Memory port' 170 @('Control - AMD port disabled','AMD port - enabled','AMD port - no upload reuse') 2
$grid=Combo 'Window grid (KiB)' 207 @('4096','2048','1024','512') 0
$inplace=Combo 'In-place windows (experimental)' 244 @('Off','On - private committed windows only') 0
$dred=Combo 'D3D12 device removal data' 281 @('Light','Full','Faults only','Off') 1
$debug=Check 'D3D12 debug layer (diagnostics; can be slower and use more RAM)' 320 $true
$panel=Check 'Show performance overlay' 352 $true
$probe=Check 'Capture detailed frame probe' 384 $false
[void](Label 'Graphics settings remain unchanged. Grid and in-place are independent tests.' 24 421 650 42)
$play=Button 'PLAY' 24 472 280 42
$play.BackColor=[Drawing.Color]::FromArgb(185,37,43)
$logs=Button 'Open logs' 316 472 160 42
$zip=Button 'ZIP latest run' 488 472 184 42
$status=Label 'Ready. Logs and exact selected overrides are saved automatically.' 24 530 648 42
$logs.Add_Click({New-Item -ItemType Directory -Path $logRoot -Force | Out-Null; Invoke-Item -LiteralPath $logRoot})
$zip.Add_Click({try {
    $latest=Get-ChildItem -LiteralPath $logRoot -Directory -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (!$latest) {throw 'No captured run found.'}
    $dest=Join-Path (Join-Path $env:USERPROFILE 'Downloads') ('VIctory-launcher-'+$latest.Name+'.zip')
    Compress-Archive -Path (Join-Path $latest.FullName '*') -DestinationPath $dest -Force
    $status.Text='ZIP: '+$dest
    Start-Process explorer.exe -ArgumentList ('/select,"'+$dest+'"')
} catch {[void][Windows.Forms.MessageBox]::Show($_.Exception.Message,'VIctory')}})
$play.Add_Click({
    try {
        if (!(Test-Path -LiteralPath $game.Text -PathType Leaf)) {throw 'Select the existing game executable.'}
        if (Get-Process victory -ErrorAction SilentlyContinue) {throw 'Close the existing VIctory process first.'}
        $more=@{
            VICTORY_SKIP_BROKEN_LISTS='0'; VICTORY_BATCH_SNAPSHOT_RETIRE='1'; VICTORY_BATCH_DESCRIPTOR_RELEASE='1'; VICTORY_COALESCE_RESOURCE_RETIRE='1';
            VICTORY_INPLACE='0'; VICTORY_INPLACE_PROBE='0'; VICTORY_ARCH_FILE_PROBE='0'; VICTORY_ARCH_ARENA_PROBE='0'; VICTORY_GPU_WRITE_JOURNAL='0'; VICTORY_PHYSICAL_SEGMENT_MB='0';
            VICTORY_AMD_UPLOAD_REUSE='0'; VICTORY_AMD_WINDOW_BUDGET_MB='0'; VICTORY_AMD_STALE_TEXTURES='0';
            VICTORY_WINDOW_KB=[string]$grid.SelectedItem; VICTORY_D3D12_DEBUG='0'; VICTORY_PANEL='0';
            VICTORY_D3D12_DRED=@('light','1','faults','0')[$dred.SelectedIndex]; VICTORY_LOG='info'
        }
        if ($profile.SelectedIndex -gt 0) { $more.VICTORY_AMD_WINDOW_BUDGET_MB='96'; $more.VICTORY_AMD_STALE_TEXTURES='1' }
        if ($profile.SelectedIndex -eq 1) { $more.VICTORY_AMD_UPLOAD_REUSE='1' }
        if ($inplace.SelectedIndex -eq 1) { $more.VICTORY_INPLACE='1'; $more.VICTORY_INPLACE_MB='512' }
        if ($debug.Checked) {$more.VICTORY_D3D12_DEBUG='1'}
        if ($panel.Checked) {$more.VICTORY_PANEL='1'}
        @{Game=$game.Text} | ConvertTo-Json | Set-Content -LiteralPath $ini -Encoding UTF8
        $before=@(Get-ChildItem -LiteralPath $logRoot -Directory -ErrorAction SilentlyContinue | ForEach-Object FullName)
        @('Executable='+$program; 'SHA256='+((Get-FileHash -LiteralPath $program -Algorithm SHA256).Hash); 'Profile='+$profile.SelectedItem; 'FrameProbe='+$probe.Checked; $more.GetEnumerator() | Sort-Object Name | ForEach-Object {"$($_.Name)=$($_.Value)"}) | Set-Content -LiteralPath $settingsFile -Encoding UTF8
        $f.Hide()
        try { & $runner -Exe $game.Text -More $more -FrameProbe:($probe.Checked) }
        finally {
            $new=Get-ChildItem -LiteralPath $logRoot -Directory -ErrorAction SilentlyContinue | Where-Object {$_.FullName -notin $before} | Sort-Object LastWriteTime -Descending | Select-Object -First 1
            if ($new) {Copy-Item -LiteralPath $settingsFile -Destination (Join-Path $new.FullName 'launcher-settings.txt') -Force; $status.Text='Run finished. ZIP latest run to export logs.'} else {$status.Text='No new log directory. Check console output.'}
            $f.Show()
        }
    } catch {[void][Windows.Forms.MessageBox]::Show($_.Exception.Message,'VIctory'); $f.Show()}
})
[void]$f.ShowDialog()
$f.Dispose()
