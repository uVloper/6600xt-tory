# VIctory structural memory port (on top of Stage 4 + AMD memory port). Place this file in the repository's scripts directory.
# Uses the existing play-max-perf -> play-s -> capture-play chain.
# No downloads, elevation, security changes, or game-file modifications.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$repo = Split-Path -Parent $PSScriptRoot
$runner = Join-Path $PSScriptRoot 'play-max-perf.ps1'
$program = Join-Path $repo 'target\diag\victory.exe'
$logRoot = Join-Path $env:LOCALAPPDATA 'VIctory\logs\series-s'
$configRoot = Join-Path $env:LOCALAPPDATA 'VIctory'
$ini = Join-Path $configRoot 'launcher-structural.json'
$settingsFile = Join-Path $configRoot 'launcher-structural-last-run.txt'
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
[void](Label 'Structural memory | V2-20 | diagnostics build' 24 61 650)
[void](Label 'Game executable' 24 97 180)
$game=New-Object Windows.Forms.TextBox; $game.Location=New-Object Drawing.Point(24,125); $game.Size=New-Object Drawing.Size(552,27); $game.Text=$lastGame; $f.Controls.Add($game)
$browse=Button 'Browse...' 585 123 87 29
$browse.Add_Click({$d=New-Object Windows.Forms.OpenFileDialog; $d.Filter='Game executable (*.exe)|*.exe'; $d.CheckFileExists=$true; if ($d.ShowDialog() -eq [Windows.Forms.DialogResult]::OK) {$game.Text=$d.FileName}; $d.Dispose()})
$profile=Combo 'Memory port' 170 @('Control - Stage 4','AMD memory port','Canonical windows (experimental)','Physical sections (experimental)','Flat windows + prelude pool (recommended)','V2 shared backing (experimental)','V2 descriptor ownership (experimental)','V2 coherency coverage (experimental)','V2 retirement scheduler (experimental)','V2 renderer (experimental)','V2 integrated async (experimental)','V2-12 - baseline (control)','V2-18 - CPU and snapshots (test)','V2-18 - GPU comparisons (test)','V2-18 - combined (test)','V2-18 - combined + coverage (experimental)','V2-19 - small snapshot heap (test)','V2-20 - combined + WC no-back (test)','V2-21 - WC no-back + section regions (experimental)') 17
$grid=Combo 'Window grid (KiB)' 207 @('512','1024','2048','4096') 0
$inplace=Combo 'In-place windows (experimental)' 244 @('Off','On - private committed windows only') 0
$dred=Combo 'D3D12 device removal data' 281 @('Light','Full','Faults only','Off') 0
$debug=Check 'D3D12 debug layer (diagnostics; can be slower and use more RAM)' 320 $false
$panel=Check 'Show performance overlay' 352 $true
$probe=Check 'Capture detailed frame probe' 384 $false
[void](Label 'V2-20: WC no-back over V2-18 combined; compare with V2-18 combined (14).' 24 421 650 42)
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
            VICTORY_CANONICAL_WINDOWS='0'; VICTORY_STATE_PRELUDE_POOL='0'; VICTORY_SECTION_PORT='0'; VICTORY_SECTION_PORT_MB='512'; VICTORY_V2_SHARED_BACKING='0'; VICTORY_V2_DESCRIPTOR_RETIRE='0'; VICTORY_V2_COHERENCY='0'; VICTORY_V2_RETIREMENT='0'; VICTORY_V2_RENDERER='0'; VICTORY_BATCH_DESCRIPTOR_READS='0'; VICTORY_TEXTURE_SERVICE_INDEX='0'; VICTORY_DEFERRED_METADATA_REUSE='0';
            VICTORY_SMALL_SNAPSHOT_HEAP='0'; VICTORY_FINE_SNAPSHOT_COMMIT='0'; VICTORY_SNAPSHOT_FIT='0'; VICTORY_CONTAINING_WINDOWS='0'; VICTORY_SPARSE_DESCRIPTOR_RECORDS='0'; VICTORY_PACED_ALLOCATOR_TRIM='0'; VICTORY_INDEX_PICKED_WRITES='0'; VICTORY_CARD_SMALL_MB='0';
            VICTORY_WC_NO_BACK='0'; VICTORY_WC_KEEP_STORES='0'; VICTORY_WC_STATS='0'; VICTORY_SECTION_PORT_REGIONS='0'; VICTORY_SECTION_PORT_ASYNC='0';
            VICTORY_WINDOW_KB=[string]$grid.SelectedItem; VICTORY_D3D12_DEBUG='0'; VICTORY_PANEL='0';
            VICTORY_D3D12_DRED=@('light','1','faults','0')[$dred.SelectedIndex]; VICTORY_LOG='info'
        }
        if ($profile.SelectedIndex -gt 0) { $more.VICTORY_AMD_WINDOW_BUDGET_MB='96'; $more.VICTORY_AMD_STALE_TEXTURES='1' }
        if ($profile.SelectedIndex -gt 0) { $more.VICTORY_AMD_UPLOAD_REUSE='1' }
        if ($inplace.SelectedIndex -eq 1) { $more.VICTORY_INPLACE='1'; $more.VICTORY_INPLACE_MB='512' }
        if ($profile.SelectedIndex -eq 2 -or $profile.SelectedIndex -eq 3) {
            $more.VICTORY_CANONICAL_WINDOWS='1'
            $more.VICTORY_STICKY_WINDOWS='1'
            $more.VICTORY_INPLACE='0'
        }
        if ($profile.SelectedIndex -ge 4) {
            $more.VICTORY_STATE_PRELUDE_POOL='1'
            $more.VICTORY_STICKY_WINDOWS='1'
            $more.VICTORY_INPLACE='0'
        }
        if ($profile.SelectedIndex -eq 3 -or $profile.SelectedIndex -eq 5) {
            $warning = 'Experimental shared physical memory. GPU alias coherence is not fully validated. This disables asynchronous submissions and may crash or be slower. Continue?'
            if ([Windows.Forms.MessageBox]::Show($warning,'Experimental profile','YesNo','Warning') -ne [Windows.Forms.DialogResult]::Yes) {return}
            $more.VICTORY_SECTION_PORT='1'
            if ($profile.SelectedIndex -eq 5) { $more.VICTORY_V2_SHARED_BACKING='1' }
            $more.VICTORY_RELAY='0'; $more.VICTORY_LATE_WAIT='0'; $more.VICTORY_THIN='0'
            $more.VICTORY_UPLOAD_AHEAD='0'; $more.VICTORY_RELAY_COPY='0'
            $more.VICTORY_HEAP_SYNC_ASIDE='0'; $more.VICTORY_HEAP_SYNC='1'
        }
        if ($profile.SelectedIndex -eq 6) { $more.VICTORY_V2_DESCRIPTOR_RETIRE='1' }
        if ($profile.SelectedIndex -eq 7) { $more.VICTORY_V2_COHERENCY='1' }
        if ($profile.SelectedIndex -eq 8) { $more.VICTORY_V2_RETIREMENT='1' }
        if ($profile.SelectedIndex -in @(9,10)) { $more.VICTORY_V2_RENDERER='1' }
        if ($profile.SelectedIndex -eq 10) {
            $warning = 'Experimental V2 descriptor retirement, coherency and scheduler together. Physical sharing remains off. Continue?'
            if ([Windows.Forms.MessageBox]::Show($warning,'Experimental profile','YesNo','Warning') -ne [Windows.Forms.DialogResult]::Yes) {return}
            $more.VICTORY_V2_DESCRIPTOR_RETIRE='1'; $more.VICTORY_V2_COHERENCY='1'; $more.VICTORY_V2_RETIREMENT='1'
        }
        if ($profile.SelectedIndex -ge 11) {
            $more.VICTORY_BATCH_DESCRIPTOR_READS='1'; $more.VICTORY_TEXTURE_SERVICE_INDEX='1'; $more.VICTORY_DEFERRED_METADATA_REUSE='1'
            $more.VICTORY_CARD_BUFFERS_MIN_MB='16'; $more.VICTORY_CARD_BUFFERS_MIN_KB='0'; $more.VICTORY_CARD_BUFFERS_MB='512'; $more.VICTORY_CARD_ALL='0'; $more.VICTORY_KEEP_SNAPSHOTS='0'
        }
        if ($profile.SelectedIndex -in @(12,14,15,16,17,18)) {
            $more.VICTORY_FINE_SNAPSHOT_COMMIT='1'; $more.VICTORY_SNAPSHOT_FIT='1'; $more.VICTORY_CONTAINING_WINDOWS='1'
            $more.VICTORY_SPARSE_DESCRIPTOR_RECORDS='1'; $more.VICTORY_PACED_ALLOCATOR_TRIM='1'; $more.VICTORY_INDEX_PICKED_WRITES='1'
        }
        if ($profile.SelectedIndex -in @(13,14,15,16,17,18)) {
            $more.VICTORY_CARD_BUFFERS_MIN_MB='1'; $more.VICTORY_CARD_BUFFERS_MIN_KB='0'; $more.VICTORY_CARD_BUFFERS_MB='768'; $more.VICTORY_CARD_SMALL_MB='256'; $more.VICTORY_CARD_ALL='0'
        }
        if ($profile.SelectedIndex -eq 16) { $more.VICTORY_SMALL_SNAPSHOT_HEAP='1' }
        # V2-20: shaders' writes into write-combined title memory stay on the card (port of eikkapine/victory-amd).
        if ($profile.SelectedIndex -in @(17,18)) { $more.VICTORY_WC_NO_BACK='1'; $more.VICTORY_WC_KEEP_STORES='1'; $more.VICTORY_WC_STATS='1' }
        # V2-21: the title's 32-bit graphics heap in place as one region per physical stretch,
        # with asynchronous submissions kept on (as eikkapine/victory-amd's renderer port #1).
        if ($profile.SelectedIndex -eq 18) {
            $warning = 'Experimental: title graphics memory read and written by the GPU in place, with asynchronous submissions. May show artifacts or lose the device. Continue?'
            if ([Windows.Forms.MessageBox]::Show($warning,'Experimental profile','YesNo','Warning') -ne [Windows.Forms.DialogResult]::Yes) {return}
            $more.VICTORY_SECTION_PORT='1'; $more.VICTORY_SECTION_PORT_MB='512'; $more.VICTORY_SECTION_PORT_REGIONS='1'; $more.VICTORY_SECTION_PORT_ASYNC='1'
        }
        if ($profile.SelectedIndex -eq 15) { $more.VICTORY_V2_COHERENCY='1' }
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
