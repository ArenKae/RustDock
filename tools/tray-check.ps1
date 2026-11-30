param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0,
    [int] $Restarts = 20,
    [int] $IdleSeconds = 20
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\tray-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdtray.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
if (-not ('TrayNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TrayNative.cs')
}
Add-Type -AssemblyName System.Drawing
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_CLOSE = 0x0010
$MENU_CLASS = '#32768'
$TOOLTIP = 'RustDock'

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  {0}: {1} {2}" -f $result, $Name, $Detail)
}

function Wait-Until([scriptblock] $Condition, [double] $TimeoutSeconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        $value = & $Condition
        if ($value) {
            return $value
        }
        Start-Sleep -Milliseconds 50
    }
    $null
}

function Get-Count([string] $Text) {
    @(Select-String -Path $log -SimpleMatch $Text).Count
}

function Save-Region([int] $Left, [int] $Top, [int] $Width, [int] $Height, [string] $Name) {
    $bitmap = [System.Drawing.Bitmap]::new($Width, $Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($Left, $Top, 0, 0, $bitmap.Size)
        $path = Join-Path $work "$Name.png"
        $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        Write-Host "    screenshot: $path"
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Save-TrayCorner([string] $Name) {
    Save-Region ($screen.Right - 600) ($screen.Top - 360) 600 ($screen.Bottom - $screen.Top + 360) $Name
}

function Get-AllIcons {
    @([TrayNative]::All())
}

function Get-OwnIcons {
    @(Get-AllIcons | Where-Object { $_.OwnerProcess -eq $process.Id })
}

function Test-Target([int] $X, [int] $Y, [string[]] $Classes, [string] $What) {
    $class = [TestNative]::ClassOf([TestNative]::RootWindowAt($X, $Y))
    if ($Classes -notcontains $class) {
        Add-Check "the window under the pointer is the intended target ($What)" $false "class=$class, click skipped"
        return $false
    }
    $true
}

function Move-To([int] $X, [int] $Y) {
    [TestNative]::MovePointer($X, $Y)
    Start-Sleep -Milliseconds 250
}

function Click-Taskbar([int] $X, [int] $Y, [string] $What) {
    if (Test-Target $X $Y @('Shell_TrayWnd') $What) {
        Move-To $X $Y
        [TestNative]::Click($X, $Y)
        $true
    }
}

function Close-Overflow {
    if ([TrayNative]::OverflowVisible()) {
        [void](Click-Taskbar $emptyTaskbar.X $emptyTaskbar.Y 'an empty part of the taskbar')
        [void](Wait-Until { -not [TrayNative]::OverflowVisible() } 2)
    }
}

function Show-Icon {
    $icon = Get-OwnIcons | Select-Object -First 1
    if (-not $icon) { return $null }
    $inOverflow = $icon.Toolbar -eq [TrayNative]::OverflowToolbar()
    if ($inOverflow -and -not [TrayNative]::OverflowVisible()) {
        $chevron = [TrayNative]::ChevronCenter()
        if (-not $chevron) { return $null }
        if (-not (Click-Taskbar $chevron[0] $chevron[1] 'notification chevron')) { return $null }
        if (-not (Wait-Until { [TrayNative]::OverflowVisible() } 3)) { return $null }
        Start-Sleep -Milliseconds 500
        $icon = Get-OwnIcons | Select-Object -First 1
    }
    $icon
}

function Get-Menu {
    foreach ($candidate in [TestNative]::VisibleWindows()) {
        if ([TestNative]::ProcessOf($candidate) -eq $process.Id -and [TestNative]::ClassOf($candidate) -eq $MENU_CLASS) { return $candidate }
    }
}


function Click-Icon([string] $Button) {
    $icon = Show-Icon
    if (-not $icon) { return $null }
    $x = $icon.CenterX
    $y = $icon.CenterY
    if (-not (Test-Target $x $y @('Shell_TrayWnd', 'NotifyIconOverflowWindow') 'tray icon')) { return $null }
    Move-To $x $y
    if ($Button -eq 'right') { [TestNative]::RightClick($x, $y) } else { [TestNative]::Click($x, $y) }
    [pscustomobject]@{ X = $x; Y = $y }
}

function Open-TrayMenu([string] $Shot) {
    $at = Click-Icon 'right'
    if (-not $at) { return $null }
    $menu = Wait-Until { Get-Menu } 3
    if ($menu -and $Shot) {
        Start-Sleep -Milliseconds 300
        Save-TrayCorner $Shot
    }
    [pscustomobject]@{ Menu = $menu; At = $at }
}

function Invoke-MenuEntry([IntPtr] $Menu, [string] $Entry) {
    $labels = [TrayNative]::MenuLabels($Menu)
    $index = [Array]::FindIndex($labels, [Predicate[string]] { param($label) $label -like "$Entry*" })
    $center = if ($index -ge 0) { [TrayNative]::MenuItemCenter($Menu, $index) }
    if (-not $center) {
        Add-Check "the menu entry '$Entry' can be located" $false "labels=$($labels -join ' | ')"
        return $false
    }
    if ([TestNative]::RootWindowAt($center[0], $center[1]) -ne $Menu) {
        Add-Check "the window under the pointer is the menu ($Entry)" $false 'click skipped'
        return $false
    }
    Move-To $center[0] $center[1]
    [TestNative]::Click($center[0], $center[1])
    $true
}

function Get-SettingsWindow {
    $window = [TestNative]::FindProcessWindow([uint32]$process.Id, '', 'RustDock Settings')
    if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window }
}

function Close-Settings {
    $window = Get-SettingsWindow
    if ($window) {
        [void][TestNative]::PostMessageW($window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        [void](Wait-Until { -not (Get-SettingsWindow) } 3)
    }
}

$line = & $copy --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($line -match 'name="([^"]*)" primary=\w+ dpi=(\d+) bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) work=\S+ id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$target = [pscustomobject]@{ Name = $Matches[1]; Id = $Matches[7] }
Write-Host "== dock on $($target.Name)"

$config = Join-Path $work 'config.json'
@{
    dock  = @{ monitor = @{ device_path = $target.Id; name = $target.Name }; edge = 'bottom' }
    items = @(@{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } })
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$log = Join-Path $work 'rustdock.log'

$taskbar = [TrayNative]::Taskbar()
if ($taskbar -eq [IntPtr]::Zero) { throw 'the taskbar was not found' }
$rect = [TestNative+RECT]::new()
[void][TestNative]::GetWindowRect($taskbar, [ref] $rect)
$screen = [pscustomobject]@{ Left = $rect.Left; Top = $rect.Top; Right = $rect.Right; Bottom = $rect.Bottom }
$emptyTaskbar = [pscustomobject]@{ X = $screen.Left + [int](($screen.Right - $screen.Left) * 0.6); Y = $screen.Top + 25 }

function Test-Ghost($Icon) {
    $Icon.OwnerProcess -eq 0 -or ($Icon.Text -eq $TOOLTIP -and [TestNative]::ClassOf($Icon.OwnerWindow) -ne 'RustDock.EventSink')
}

function Clear-Ghosts {
    $ghosts = @(Get-AllIcons | Where-Object { Test-Ghost $_ })
    if ($ghosts.Count -eq 0) { return 0 }
    $chevron = [TrayNative]::ChevronCenter()
    if ($chevron -and (Click-Taskbar $chevron[0] $chevron[1] 'notification chevron')) {
        [void](Wait-Until { [TrayNative]::OverflowVisible() } 3)
        Start-Sleep -Milliseconds 400
    }
    foreach ($icon in Get-AllIcons) {
        [TestNative]::MovePointer($icon.CenterX, $icon.CenterY)
        Start-Sleep -Milliseconds 40
    }
    Close-Overflow
    $ghosts.Count
}

$process = $null
$ghostsFound = Clear-Ghosts
$baseline = (Get-AllIcons).Count
Add-Check 'no RustDock icon is in the notification area before the run' (@(Get-AllIcons | Where-Object { $_.Text -eq $TOOLTIP }).Count -eq 0) "icons=$baseline, ghosts of earlier killed copies swept=$ghostsFound"

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
try {
    $process = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $ready = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'fullscreen detection registered' -Quiet) } 15
    Add-Check 'the dock starts' ([bool]$ready)
    $sink = [TestNative]::FindProcessWindow([uint32]$process.Id, 'RustDock.EventSink', '')
    Add-Check 'the event window exists' ($sink -ne [IntPtr]::Zero)

    Write-Host '-- the icon'
    Add-Check 'the tray icon was registered once at startup' ((Get-Count 'tray icon registered') -eq 1)
    $own = Wait-Until { $found = Get-OwnIcons; if ($found.Count -eq 1) { $found } } 5
    Add-Check 'one icon of this process is in the notification area' ([bool]$own) "icons=$((Get-OwnIcons).Count)"
    Add-Check 'it is the only addition' ((Get-AllIcons).Count -eq $baseline + 1) "icons=$((Get-AllIcons).Count) baseline=$baseline"
    Add-Check "its tooltip is '$TOOLTIP'" (@(Get-OwnIcons)[0].Text -eq $TOOLTIP) "text='$(@(Get-OwnIcons)[0].Text)'"
    Add-Check 'it belongs to the event window' (@(Get-OwnIcons)[0].OwnerWindow -eq $sink)
    Save-TrayCorner 'tray-icon'

    Write-Host '-- the right-click menu'
    $opened = Open-TrayMenu 'tray-menu'
    $menu = if ($opened) { $opened.Menu }
    Add-Check 'a right click opens a menu' ([bool]$menu)
    if ($menu) {
        $entries = [TrayNative]::MenuLabels($menu) -join ' | '
        Add-Check 'the menu offers Dock settings and Quit RustDock, in that order' ($entries -eq 'Dock settings… | Quit RustDock') $entries
        $bounds = [TestNative+RECT]::new()
        [void][TestNative]::GetWindowRect($menu, [ref] $bounds)
        $near = [Math]::Abs($bounds.Right - $opened.At.X) -le 90 -or [Math]::Abs($bounds.Left - $opened.At.X) -le 90
        $above = $bounds.Bottom -le $opened.At.Y + 90
        $inside = $bounds.Left -ge $screen.Left -and $bounds.Right -le $screen.Right -and $bounds.Top -ge 0 -and $bounds.Bottom -le $screen.Bottom
        Add-Check 'the menu opens next to the click, above the taskbar and on its screen' ($near -and $above -and $inside) "menu=$($bounds.Left),$($bounds.Top),$($bounds.Right),$($bounds.Bottom) click=$($opened.At.X),$($opened.At.Y)"
        Add-Check 'opening the menu runs no action' ((Get-Count 'menu action') -eq 0)
        [void](Click-Taskbar $emptyTaskbar.X $emptyTaskbar.Y 'an empty part of the taskbar')
        Add-Check 'a click elsewhere closes the menu' ([bool](Wait-Until { -not (Get-Menu) } 3))
        Start-Sleep -Milliseconds 400
        Add-Check 'closing it that way runs no action' ((Get-Count 'menu action') -eq 0)
    }
    Close-Overflow

    Write-Host '-- the menu entry Dock settings'
    $opened = Open-TrayMenu $null
    if ($opened -and $opened.Menu) {
        [void](Invoke-MenuEntry $opened.Menu 'Dock settings')
    }
    $settings = Wait-Until { Get-SettingsWindow } 5
    Add-Check 'Dock settings opens the settings window' ([bool]$settings)
    Add-Check 'the menu closed after the choice' (-not (Get-Menu))
    Add-Check 'the choice went through the dock menu action' ((Get-Count 'menu action action=DockSettings') -eq 1)
    if ($settings) {
        Start-Sleep -Milliseconds 500
        $bounds = [TestNative+RECT]::new()
        [void][TestNative]::GetWindowRect($settings, [ref] $bounds)
        Save-Region $bounds.Left $bounds.Top ($bounds.Right - $bounds.Left) ($bounds.Bottom - $bounds.Top) 'settings-from-menu'
    }
    Close-Settings
    Add-Check 'the settings window closes' (-not (Get-SettingsWindow))
    Close-Overflow

    Write-Host '-- left click'
    [void](Click-Icon 'left')
    $settings = Wait-Until { Get-SettingsWindow } 5
    Add-Check 'a left click opens the settings window' ([bool]$settings)
    Add-Check 'no menu is left open after a left click' (-not (Get-Menu))
    Add-Check 'it is also a dock settings action' ((Get-Count 'menu action action=DockSettings') -eq 2)
    Close-Settings
    Close-Overflow

    Write-Host '-- TaskbarCreated'
    $message = [TestNative]::RegisterWindowMessageW('TaskbarCreated')
    $registered = Get-Count 'tray icon registered'
    [void][TestNative]::PostMessageW($sink, $message, [IntPtr]::Zero, [IntPtr]::Zero)
    Add-Check 'the icon is added again after one TaskbarCreated' ([bool](Wait-Until { (Get-Count 'tray icon registered') -eq $registered + 1 } 4))
    Start-Sleep -Milliseconds 800
    Add-Check 'and there is still exactly one icon of this process' ((Get-OwnIcons).Count -eq 1 -and (Get-AllIcons).Count -eq $baseline + 1) "own=$((Get-OwnIcons).Count) total=$((Get-AllIcons).Count) baseline=$baseline"
    for ($round = 1; $round -le $Restarts; $round++) {
        [void][TestNative]::PostMessageW($sink, $message, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 150
    }
    Add-Check "the icon is added once per message ($Restarts more)" ([bool](Wait-Until { (Get-Count 'tray icon registered') -eq $registered + 1 + $Restarts } 10))
    Start-Sleep -Seconds 1
    Add-Check "there is still exactly one icon after $Restarts more" ((Get-OwnIcons).Count -eq 1 -and (Get-AllIcons).Count -eq $baseline + 1) "own=$((Get-OwnIcons).Count) total=$((Get-AllIcons).Count) baseline=$baseline"
    Add-Check 'the re-added icon keeps its tooltip' (@(Get-OwnIcons)[0].Text -eq $TOOLTIP)

    Write-Host '-- the menu still works after the restarts'
    $opened = Open-TrayMenu 'tray-menu-after-restarts'
    Add-Check 'a right click opens the menu again' ([bool]($opened -and $opened.Menu))
    if ($opened -and $opened.Menu) {
        [void](Click-Taskbar $emptyTaskbar.X $emptyTaskbar.Y 'an empty part of the taskbar')
        [void](Wait-Until { -not (Get-Menu) } 3)
    }
    Close-Overflow

    Write-Host '-- idle'
    [TestNative]::MovePointer($emptyTaskbar.X, $screen.Top - 200)
    $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $process.Id -Seconds $IdleSeconds
    Add-Check 'idle CPU and wakeups are zero with the icon in place' ([bool]$idle.IdleOk) "cpu_ms=$($idle.CpuMs) wakeups=$($idle.OtherSwitchesPerSec) input_wakeups=$($idle.InputSwitchesPerSec) cursor_moved=$($idle.CursorMoved)"

    Write-Host '-- Quit'
    $opened = Open-TrayMenu $null
    if ($opened -and $opened.Menu) {
        [void](Invoke-MenuEntry $opened.Menu 'Quit RustDock')
    }
    $exited = $process.WaitForExit(6000)
    Add-Check 'Quit ends the process' $exited
    Add-Check 'the shutdown was orderly' ((Get-Count 'shutting down reason="quit" orderly=true') -eq 1)
    $gone = Wait-Until { (Get-AllIcons).Count -eq $baseline } 3
    Add-Check 'the icon is gone at once, with no ghost left to clear by hovering' ([bool]$gone) "icons=$((Get-AllIcons).Count) baseline=$baseline"
    Close-Overflow
    Save-TrayCorner 'tray-after-quit'
    $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
    Add-Check 'no warnings, errors or panics' ($problems.Count -eq 0) (($problems | Select-Object -First 2) -join ' | ')
}
catch {
    Add-Check 'tray check' $false "$_"
}
finally {
    if ($null -ne $process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
