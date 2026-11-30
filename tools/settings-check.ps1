param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [int] $Monitor = 0
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\settings-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_CLOSE = 0x0010
$WM_SETTEXT = 0x000C
$WM_COMMAND = 0x0111
$BM_CLICK = 0x00F5
$IDOK = 1
$VK_ESCAPE = 0x1B
$VK_UP = 0x26
$VK_DOWN = 0x28
$EDGES = @('Bottom', 'Top', 'Left', 'Right')
$LABEL_MODES = @('On hover', 'Never')
$THEME_MODES = @('System', 'Light', 'Dark')
$PLATE_DARK = 0x1f
$PLATE_LIGHT = 0xf3
$PLATE_TOLERANCE = 3
$TITLE_BAR_HEIGHT = 31
$VK_TAB = 0x09
$VK_RETURN = 0x0D
$VK_CONTROL = 0x11
$VK_A = 0x41
$VK_NUMPAD0 = 0x60
$PRESETS = @('Task Manager', 'Control Panel', 'Recycle Bin', 'This PC', 'Desktop', 'Documents', 'Downloads')
$GWL_EXSTYLE = -20
$WS_EX_TOPMOST = 0x8
$WS_EX_APPWINDOW = 0x40000
$TILE_PADDING = 2
$DOCK_PADDING = 8
$SPACING = 8
$STACK_PADDING = 12
$STACK_HEADER = 44
$STACK_CELL_WIDTH = 96
$STACK_NAME_LINE = 15
$STACK_ICON = 48
$STACK_CELL_FRAME = 20
$LOWER_WAIT_MS = 700
$Uia = [System.Windows.Automation.AutomationElement]
$Scope = [System.Windows.Automation.TreeScope]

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
        Start-Sleep -Milliseconds 100
    }
    $null
}

function Get-LogCount([string] $Pattern) {
    @(Select-String -Path $log -Pattern $Pattern).Count
}

function Get-LastLogField([string] $Pattern, [string] $Field) {
    $line = @(Select-String -Path $log -Pattern $Pattern | ForEach-Object Line) | Select-Object -Last 1
    if ($line -match "$Field=`"?([^`" ]+)") { $Matches[1] }
}

function Get-Config {
    Get-Content -LiteralPath $config -Raw | ConvertFrom-Json
}

function Wait-Config([scriptblock] $Check) {
    [bool](Wait-Until { try { & $Check (Get-Config) } catch { $false } } 5)
}

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Save-Window([IntPtr] $Window, [string] $Name) {
    $rect = Get-Rect $Window
    $bitmap = [System.Drawing.Bitmap]::new($rect.Right - $rect.Left, $rect.Bottom - $rect.Top)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bitmap.Size)
        $path = Join-Path $work "$Name.png"
        $bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
        Write-Host "    screenshot: $path"
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Get-WindowsAppsLight {
    try {
        [int](Get-ItemPropertyValue -LiteralPath 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' -Name 'AppsUseLightTheme') -ne 0
    }
    catch { $true }
}

function Get-RegionLuma([int] $Left, [int] $Top, [int] $Width, [int] $Height) {
    $bitmap = [System.Drawing.Bitmap]::new($Width, $Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($Left, $Top, 0, 0, $bitmap.Size)
        $sum = 0.0
        $count = 0
        for ($y = 0; $y -lt $Height; $y += 5) {
            for ($x = 0; $x -lt $Width; $x += 5) {
                $pixel = $bitmap.GetPixel($x, $y)
                $sum += (0.2126 * $pixel.R + 0.7152 * $pixel.G + 0.0722 * $pixel.B) / 255
                $count++
            }
        }
        [math]::Round($sum / $count, 3)
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Get-ScreenPixel([int] $X, [int] $Y) {
    $bitmap = [System.Drawing.Bitmap]::new(1, 1)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($X, $Y, 0, 0, $bitmap.Size)
        $bitmap.GetPixel(0, 0)
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Get-WindowTone([IntPtr] $Window) {
    $rect = Get-Rect $Window
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    $bar = [int]([TestNative]::GetDpiForWindow($Window) / 96 * $TITLE_BAR_HEIGHT)
    [pscustomobject]@{
        Page = Get-RegionLuma ($rect.Left + [int]($width * 0.1)) ($rect.Top + $bar + 10) ([int]($width * 0.8)) ($height - $bar - 40)
        Bar  = Get-RegionLuma ($rect.Left + [int]($width * 0.6)) ($rect.Top + 4) ([int]($width * 0.22)) ($bar - 10)
    }
}

function Test-PlateColor($Pixel, [int] $Level) {
    [math]::Abs($Pixel.R - $Level) -le $PLATE_TOLERANCE -and [math]::Abs($Pixel.G - $Level) -le $PLATE_TOLERANCE -and [math]::Abs($Pixel.B - $Level) -le $PLATE_TOLERANCE
}

function Get-ProcessWindow([string] $Title) {
    $window = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', $Title)
    if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } else { $null }
}

function Get-Dialog {
    foreach ($candidate in [TestNative]::VisibleWindows()) {
        if ([TestNative]::ProcessOf($candidate) -eq $rustdock.Id -and [TestNative]::ClassOf($candidate) -eq '#32770') { return $candidate }
    }
}

function Test-DockLowered {
    ([TestNative]::GetWindowLong($dock, $GWL_EXSTYLE) -band $WS_EX_TOPMOST) -eq 0
}

function Move-PointerAway {
    [TestNative]::MovePointer($workArea.Left + [int]($workArea.Width / 2), $workArea.Top + [int]($workArea.Height / 3))
}

function Type-Number($Root, [IntPtr] $Window, [string] $Name, [string] $Digits, [byte] $CommitKey) {
    $field = Find-Element $Root $Name 'Spinner'
    if (-not $field) { return $false }
    $visibleBottom = (Get-Rect $Window).Bottom - [int](16 * [TestNative]::GetDpiForWindow($Window) / 96)
    for ($attempt = 0; $attempt -lt 5 -and $field.Current.BoundingRectangle.Bottom -gt $visibleBottom; $attempt++) {
        Scroll-Page $Window -1
        $field = Find-Element $Root $Name 'Spinner'
    }
    if (-not $field) { return $false }
    $box = $field.Current.BoundingRectangle
    $x = [int]($box.X + 40)
    $y = [int]($box.Y + $box.Height / 2)
    if ([TestNative]::RootWindowAt($x, $y) -ne $Window) {
        Add-Check "the $Name field is under the click point" $false 'typing skipped'
        return $false
    }
    [TestNative]::Click($x, $y)
    Start-Sleep -Milliseconds 200
    if ([TestNative]::GetForegroundWindow() -ne $Window) {
        Add-Check "the settings window has the foreground before typing ($Name)" $false 'typing skipped'
        return $false
    }
    [TestNative]::KeyChord($VK_CONTROL, $VK_A)
    foreach ($digit in $Digits.ToCharArray()) {
        [TestNative]::TypeKey([byte]($VK_NUMPAD0 + [int]::Parse([string]$digit)))
        Start-Sleep -Milliseconds 60
    }
    Start-Sleep -Milliseconds 300
    [TestNative]::TypeKey($CommitKey)
    $true
}

function Scroll-Page([IntPtr] $Window, [int] $Notches) {
    $rect = Get-Rect $Window
    $x = [int]($rect.Left + 0.3 * ($rect.Right - $rect.Left))
    $y = [int]($rect.Top + 0.5 * ($rect.Bottom - $rect.Top))
    if ([TestNative]::RootWindowAt($x, $y) -ne $Window) { return }
    [TestNative]::Wheel($x, $y, $Notches)
    Start-Sleep -Milliseconds 300
}

# Slint leaves rows outside the scrolled viewport out of the UI Automation tree, so a control of
# the settings window that is not found is looked for by scrolling the page down and then up.
function Find-Element($Root, [string] $Name, [string] $Type = '', [double] $TimeoutSeconds = 5) {
    $byName = [System.Windows.Automation.PropertyCondition]::new($Uia::NameProperty, $Name)
    if ($Type) {
        $controlType = [System.Windows.Automation.ControlType]::$Type
        $byName = [System.Windows.Automation.AndCondition]::new($byName,
            [System.Windows.Automation.PropertyCondition]::new($Uia::ControlTypeProperty, $controlType))
    }
    $found = Wait-Until { $Root.FindFirst($Scope::Descendants, $byName) } 0.4
    if ($found) { return $found }
    $window = [IntPtr]$Root.Current.NativeWindowHandle
    if ($window -ne [IntPtr]::Zero -and $Root.Current.Name -eq 'RustDock Settings') {
        foreach ($notches in -4, 4) {
            for ($step = 0; $step -lt 10; $step++) {
                Scroll-Page $window $notches
                $found = $Root.FindFirst($Scope::Descendants, $byName)
                if ($found) { return $found }
            }
        }
    }
    Wait-Until { $Root.FindFirst($Scope::Descendants, $byName) } $TimeoutSeconds
}

function Get-Pattern($Element, $Pattern) {
    $found = $null
    if ($Element.TryGetCurrentPattern($Pattern, [ref] $found)) { $found } else { $null }
}

function Invoke-Element($Element, [IntPtr] $Window, [string] $What) {
    if (-not $Element) {
        Add-Check "$What is exposed to UI Automation" $false
        return $false
    }
    $invoke = Get-Pattern $Element ([System.Windows.Automation.InvokePattern]::Pattern)
    if ($invoke) { $invoke.Invoke(); return $true }
    $select = Get-Pattern $Element ([System.Windows.Automation.SelectionItemPattern]::Pattern)
    if ($select) { $select.Select(); return $true }
    $toggle = Get-Pattern $Element ([System.Windows.Automation.TogglePattern]::Pattern)
    if ($toggle) { $toggle.Toggle(); return $true }
    $box = $Element.Current.BoundingRectangle
    $x = [int]($box.X + $box.Width / 2)
    $y = [int]($box.Y + $box.Height / 2)
    if ([TestNative]::RootWindowAt($x, $y) -ne $Window) {
        Add-Check "$What is under the click point" $false 'click skipped'
        return $false
    }
    [TestNative]::Click($x, $y)
    $true
}

function Set-Text($Root, [string] $Name, [string] $Text) {
    $element = Find-Element $Root $Name 'Edit'
    $value = if ($element) { Get-Pattern $element ([System.Windows.Automation.ValuePattern]::Pattern) }
    if (-not $value) { return $false }
    $value.SetValue($Text)
    $true
}

function Set-Number($Root, [string] $Name, [double] $Number) {
    $element = Find-Element $Root $Name 'Spinner'
    $range = if ($element) { Get-Pattern $element ([System.Windows.Automation.RangeValuePattern]::Pattern) }
    if (-not $range) { return $false }
    $range.SetValue($Number)
    $true
}

function Select-Choice($Root, [IntPtr] $Window, [string] $Combo, [string[]] $Options, [string] $Choice) {
    $element = Find-Element $Root $Combo 'ComboBox'
    $value = if ($element) { Get-Pattern $element ([System.Windows.Automation.ValuePattern]::Pattern) }
    if (-not $value) { return $false }
    $element.SetFocus()
    Start-Sleep -Milliseconds 200
    if ([TestNative]::GetForegroundWindow() -ne $Window) {
        Add-Check "the settings window has the foreground before arrow keys ($Combo)" $false 'keys skipped'
        return $false
    }
    $from = [array]::IndexOf($Options, [string]$value.Current.Value)
    $to = [array]::IndexOf($Options, $Choice)
    if ($from -lt 0 -or $to -lt 0) {
        Add-Check "the $Combo choices are known" $false "current='$($value.Current.Value)'"
        return $false
    }
    $key = if ($to -gt $from) { $VK_DOWN } else { $VK_UP }
    for ($step = 0; $step -lt [math]::Abs($to - $from); $step++) {
        [TestNative]::TypeKey($key)
        Start-Sleep -Milliseconds 150
    }
    $true
}

function Get-TilePoint([int] $Index) {
    $rect = Get-Rect $dock
    $step = [int][math]::Round($scale * ($iconSize + 2 * $TILE_PADDING + $SPACING))
    $x = $rect.Left + [int][math]::Round($scale * ($DOCK_PADDING + $TILE_PADDING + $iconSize / 2)) + $Index * $step
    [pscustomobject]@{ X = $x; Y = [int](($rect.Top + $rect.Bottom) / 2) }
}

function Open-Menu([int] $TileIndex, [string] $What) {
    $rect = Get-Rect $dock
    if ($TileIndex -ge 0) {
        $point = Get-TilePoint $TileIndex
    }
    else {
        $point = [pscustomobject]@{ X = $rect.Left + 3; Y = [int](($rect.Top + $rect.Bottom) / 2) }
    }
    $triggerY = if ($rect.Top -le $workArea.Top + 2) { $screenBounds.Top } else { $screenBounds.Bottom - 1 }
    [TestNative]::MovePointer($point.X, $triggerY)
    [void](Wait-Until { [TestNative]::RootWindowAt($point.X, $point.Y) -eq $dock } 2)
    $under = [TestNative]::RootWindowAt($point.X, $point.Y)
    if ($under -ne $dock) {
        $owner = if ([TestNative]::ProcessOf($under) -eq $rustdock.Id) { 'rustdock' } else { "pid $([TestNative]::ProcessOf($under))" }
        Add-Check "dock is under the right-click point ($What)" $false ("click skipped; found '{0}' class={1} ({2}) at {3},{4}" -f [TestNative]::TitleOf($under), [TestNative]::ClassOf($under), $owner, $point.X, $point.Y)
        return $null
    }
    [TestNative]::RightClick($point.X, $point.Y)
    Wait-Until { Get-ProcessWindow 'RustDock Menu' } 5
}

function Click-Tile([int] $TileIndex, [string] $What) {
    $point = Get-TilePoint $TileIndex
    $rect = Get-Rect $dock
    $triggerY = if ($rect.Top -le $workArea.Top + 2) { $screenBounds.Top } else { $screenBounds.Bottom - 1 }
    [TestNative]::MovePointer($point.X, $triggerY)
    [void](Wait-Until { [TestNative]::RootWindowAt($point.X, $point.Y) -eq $dock } 2)
    $under = [TestNative]::RootWindowAt($point.X, $point.Y)
    if ($under -ne $dock) {
        Add-Check "dock is under the click point ($What)" $false ("click skipped; found '{0}' at {1},{2}" -f [TestNative]::TitleOf($under), $point.X, $point.Y)
        return $false
    }
    [TestNative]::Click($point.X, $point.Y)
    $true
}

function Show-Dock {
    $rect = Get-Rect $dock
    $point = Get-TilePoint 0
    $triggerY = if ($rect.Top -le $workArea.Top + 2) { $screenBounds.Top } else { $screenBounds.Bottom - 1 }
    [TestNative]::MovePointer($point.X, $triggerY)
    [bool](Wait-Until { [TestNative]::RootWindowAt($point.X, $point.Y) -eq $dock } 2)
}

function Test-DockPlate([string] $What, [string] $Tone, [string] $Shot) {
    if (-not (Show-Dock)) {
        Add-Check "the dock comes up under the pointer ($What)" $false 'plate check skipped'
        Move-PointerAway
        return
    }
    Start-Sleep -Milliseconds 300
    $rect = Get-Rect $dock
    $corners = @((Get-ScreenPixel ($rect.Left + 3) ($rect.Top + 3)), (Get-ScreenPixel ($rect.Right - 4) ($rect.Bottom - 4)))
    $shown = ($corners | ForEach-Object { '#{0:x2}{1:x2}{2:x2}' -f $_.R, $_.G, $_.B }) -join ' '
    $dark = @($corners | Where-Object { Test-PlateColor $_ $PLATE_DARK }).Count -eq 2
    $light = @($corners | Where-Object { Test-PlateColor $_ $PLATE_LIGHT }).Count -eq 2
    $expected = switch ($Tone) {
        'dark' { $dark -and -not $light }
        'light' { $light -and -not $dark }
        default { -not $dark -and -not $light }
    }
    $name = if ($Tone -eq 'none') { "the dock draws no plate ($What)" } else { "the dock plate is $Tone ($What)" }
    Add-Check $name $expected "corners=$shown"
    Save-Window $dock $Shot
    Move-PointerAway
    Start-Sleep -Milliseconds $LOWER_WAIT_MS
}

function Test-SettingsTheme($Root, [IntPtr] $Window, [string] $Choice, [string] $Tone, [string] $Shot) {
    [void](Select-Choice $Root $Window 'Theme' $THEME_MODES $Choice)
    $mode = $Choice.ToLower()
    Add-Check "Theme $Choice is saved" (Wait-Config { param($c) $c.theme -eq $mode })
    Start-Sleep -Milliseconds 800
    $look = Get-WindowTone $Window
    $pageTone = if ($look.Page -gt 0.5) { 'light' } else { 'dark' }
    Add-Check "the settings page is $Tone with Theme $Choice" ($pageTone -eq $Tone) "page_luma=$($look.Page)"
    Write-Host "    active title bar with Theme ${Choice}: luma=$($look.Bar) (Windows shows its accent color here when title bars are colored)"
    Save-Window $Window $Shot
    $menu = Open-Menu 0 "inactive title bar, Theme $Choice"
    if (-not $menu) { return }
    Start-Sleep -Milliseconds 700
    $inactive = Get-WindowTone $Window
    $barTone = if ($inactive.Bar -gt 0.5) { 'light' } else { 'dark' }
    Add-Check "the inactive title bar is $Tone with Theme $Choice" ($barTone -eq $Tone) "bar_luma=$($inactive.Bar)"
    Move-PointerAway
    Start-Sleep -Milliseconds 300
    if ([TestNative]::GetForegroundWindow() -eq $menu) {
        [TestNative]::TypeKey($VK_ESCAPE)
    }
    [void](Wait-Until { -not (Get-ProcessWindow 'RustDock Menu') } 3)
    Start-Sleep -Milliseconds $LOWER_WAIT_MS
}

function Test-StackNameLines([int] $Lines, [int] $TileIndex) {
    $opened = Get-LogCount 'stack opened'
    if (-not (Click-Tile $TileIndex "the Small Folder tile at $Lines name line(s)")) { return }
    $stack = Wait-Until { Get-ProcessWindow 'RustDock Stack' } 5
    Add-Check "the stack opens at $Lines name line(s)" ([bool]$stack -and [bool](Wait-Until { (Get-LogCount 'stack opened') -gt $opened } 3))
    if (-not $stack) { return }
    Start-Sleep -Milliseconds 700
    $columns = [int](Get-LastLogField 'stack opened' 'columns')
    $tiles = [int](Get-LastLogField 'stack opened' 'entries')
    $rows = [int][math]::Ceiling($tiles / [math]::Max(1, $columns))
    $stackScale = [TestNative]::GetDpiForWindow($stack) / 96
    $cell = $STACK_ICON + $STACK_CELL_FRAME + $Lines * $STACK_NAME_LINE + 1
    $expectedHeight = [int][math]::Round($stackScale * ($STACK_HEADER + $rows * $cell + $STACK_PADDING))
    $expectedWidth = [int][math]::Round($stackScale * (2 * $STACK_PADDING + $columns * $STACK_CELL_WIDTH))
    $rect = Get-Rect $stack
    $height = $rect.Bottom - $rect.Top
    $width = $rect.Right - $rect.Left
    Add-Check "the stack follows $Lines name line(s)" ($tiles -eq 4 -and (Get-LastLogField 'stack opened' 'name_lines') -eq "$Lines" -and [math]::Abs($height - $expectedHeight) -le 1 -and [math]::Abs($width - $expectedWidth) -le 1) "size=${width}x${height} expected=${expectedWidth}x${expectedHeight} tiles=$tiles columns=$columns rows=$rows"
    Save-Window $stack "stack-name-lines-$Lines"
    if ([TestNative]::GetForegroundWindow() -eq $stack) {
        [TestNative]::TypeKey($VK_ESCAPE)
    }
    else {
        [void](Click-Tile $TileIndex 'the Small Folder tile to close its stack')
    }
    Add-Check "the stack at $Lines name line(s) closes" ([bool](Wait-Until { -not (Get-ProcessWindow 'RustDock Stack') } 3))
    Move-PointerAway
    Start-Sleep -Milliseconds 400
}

function Complete-Picker([string] $Path) {
    $dialog = Wait-Until { Get-Dialog } 8
    if (-not $dialog) { return $false }
    $edit = Wait-Until {
        $combo = [TestNative]::FindChild($dialog, 'ComboBoxEx32')
        $inner = if ($combo -ne [IntPtr]::Zero) { [TestNative]::FindChild($combo, 'ComboBox') } else { [IntPtr]::Zero }
        $field = if ($inner -ne [IntPtr]::Zero) { [TestNative]::FindChild($inner, 'Edit') } else { [IntPtr]::Zero }
        if ($field -eq [IntPtr]::Zero) { $field = [TestNative]::FindChild($dialog, 'Edit') }
        if ($field -eq [IntPtr]::Zero) {
            $nested = ($Uia::FromHandle($dialog)).FindFirst($Scope::Descendants, [System.Windows.Automation.PropertyCondition]::new($Uia::ClassNameProperty, 'Edit'))
            if ($nested) { $field = [IntPtr]$nested.Current.NativeWindowHandle }
        }
        if ($field -ne [IntPtr]::Zero) { $field }
    } 5
    if (-not $edit) {
        Write-Host '    picker: the file name edit was not found'
        [void][TestNative]::PostMessageW($dialog, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        return $false
    }
    Start-Sleep -Milliseconds 400
    $text = [System.Runtime.InteropServices.Marshal]::StringToHGlobalUni($Path)
    try { [void][TestNative]::SendWithTimeout($edit, $WM_SETTEXT, 0, $text.ToInt64(), 3000) }
    finally { [System.Runtime.InteropServices.Marshal]::FreeHGlobal($text) }
    Start-Sleep -Milliseconds 300
    $confirm = [TestNative]::FindChild($dialog, 'Button')
    if ($confirm -ne [IntPtr]::Zero -and [TestNative]::GetDlgCtrlID($confirm) -eq $IDOK) {
        [void][TestNative]::PostMessageW($confirm, $BM_CLICK, [IntPtr]::Zero, [IntPtr]::Zero)
    }
    else {
        [void][TestNative]::PostMessageW($dialog, $WM_COMMAND, [IntPtr]$IDOK, [IntPtr]::Zero)
    }
    $closed = [bool](Wait-Until { -not (Get-Dialog) } 5)
    if (-not $closed) {
        $leftover = Get-Dialog
        if ($leftover) { [void][TestNative]::PostMessageW($leftover, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero) }
        [void](Wait-Until { -not (Get-Dialog) } 3)
    }
    $closed
}

function Get-DockWidth {
    $rect = Get-Rect $dock
    $rect.Right - $rect.Left
}

function Get-Value($Element) {
    if ($Element) { (Get-Pattern $Element ([System.Windows.Automation.ValuePattern]::Pattern)).Current.Value }
}

function Invoke-MenuEntry([IntPtr] $Menu, [string] $Entry) {
    Invoke-Element (Find-Element ($Uia::FromHandle($Menu)) $Entry 'Button') $Menu "menu entry '$Entry'"
}

function Test-PickerSurvives([string] $What, [scriptblock] $Open) {
    $cancelled = Get-LogCount 'file picker cancelled'
    & $Open
    $dialog = Wait-Until { Get-Dialog } 8
    Add-Check "$What opens a file picker" ([bool]$dialog) $(if ($dialog) { "title='$([TestNative]::TitleOf($dialog))'" })
    if (-not $dialog) { return }
    $center = Get-TilePoint 0
    [void][TestNative]::SetCursorPos($center.X, $center.Y)
    Start-Sleep -Milliseconds 400
    Move-PointerAway
    Start-Sleep -Milliseconds 600
    [void][TestNative]::PostMessageW($dialog, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    $closed = Wait-Until { (Get-LogCount 'file picker cancelled') -gt $cancelled } 5
    Add-Check "$What picker closes without a re-entrancy panic" ([bool]$closed -and -not $rustdock.HasExited -and (Get-LogCount 'panicked') -eq 0)
}

function Find-StatusText($Root, [IntPtr] $Window, [string] $Pattern, [double] $TimeoutSeconds = 5) {
    Scroll-Page $Window -20
    $isText = [System.Windows.Automation.PropertyCondition]::new($Uia::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    Wait-Until {
        foreach ($element in $Root.FindAll($Scope::Descendants, $isText)) {
            $name = $element.Current.Name
            if ($name -like $Pattern) { return $name }
        }
    } $TimeoutSeconds
}

function ConvertTo-JsonString([string] $Text) {
    '"' + $Text.Replace('\', '\\').Replace('"', '\"') + '"'
}

function Test-TextShown($Root, [string] $Text) {
    $condition = [System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new($Uia::NameProperty, $Text),
        [System.Windows.Automation.PropertyCondition]::new($Uia::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text))
    [bool]$Root.FindFirst($Scope::Descendants, $condition)
}

function Test-KeptAsTyped($Root, [string] $What, [string] $Typed, [string] $Label, [bool] $Missing) {
    $shown = Get-Value (Find-Element $Root 'Target' 'Edit')
    Add-Check "$What stays in the field exactly as typed" ($shown -ceq $Typed) "shown=<$shown>"
    $editorShown = Test-TextShown $Root 'Program'
    $notFound = Test-TextShown $Root 'Target not found'
    $noTarget = Test-TextShown $Root 'No target yet'
    if ($Missing) {
        Add-Check "$What is flagged as not found when the path inside the quotes does not exist" ($editorShown -and $notFound -and -not $noTarget) "editor=$editorShown not_found=$notFound no_target=$noTarget"
    }
    else {
        Add-Check "$What is not flagged as missing" ($editorShown -and -not $notFound -and -not $noTarget) "editor=$editorShown not_found=$notFound no_target=$noTarget"
    }
    $saved = Wait-Config { param($c) @($c.items | Where-Object { $_.label -eq $Label -and $_.target.path -ceq $Typed }).Count -eq 1 }
    Add-Check "$What is saved as a program named '$Label' with the typed text" $saved
    $text = Get-Content -LiteralPath $config -Raw
    Add-Check "$What is written to config.json verbatim" $text.Contains('"path": ' + (ConvertTo-JsonString $Typed))
}

function Remove-SelectedItem($Root, [IntPtr] $Window, [string] $What) {
    $count = (Get-Config).items.Count
    [void](Invoke-Element (Find-Element $Root 'Remove' 'Button') $Window '"Remove"')
    Add-Check "$What can be removed again" (Wait-Config { param($c) $c.items.Count -eq $count - 1 })
}

function Open-TransferDialog($Root, [IntPtr] $Window, [string] $Button) {
    if (-not (Invoke-Element (Find-Element $Root $Button 'Button') $Window "the $Button button")) { return $null }
    Wait-Until { Get-Dialog } 8
}

function Close-TransferDialog([IntPtr] $Dialog) {
    $cancelled = Get-LogCount 'file picker cancelled'
    [void][TestNative]::PostMessageW($Dialog, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    [bool](Wait-Until { (Get-LogCount 'file picker cancelled') -gt $cancelled } 5)
}

function Import-ConfigFile($Root, [IntPtr] $Window, [string] $Path) {
    $dialog = Open-TransferDialog $Root $Window 'Import configuration…'
    [bool]$dialog -and (Complete-Picker $Path)
}

function Test-RejectedImport($Root, [IntPtr] $Window, [string] $What, [string] $Path, [string] $Message) {
    $before = Get-Content -LiteralPath $config -Raw
    $accepted = Import-ConfigFile $Root $Window $Path
    $shown = Find-StatusText $Root $Window $Message 5
    Add-Check "$What is rejected with a message" ($accepted -and [bool]$shown) "message='$shown'"
    $untouched = (Get-Content -LiteralPath $config -Raw) -eq $before -and -not (Test-Path -LiteralPath $backupPath)
    $stray = @(Get-ChildItem -LiteralPath $work -Filter 'config.invalid-*').Count
    Add-Check "$What changes nothing and leaves no backup behind" ($untouched -and $stray -eq 0 -and -not $rustdock.HasExited) "stray_backups=$stray"
}

function Start-Dock {
    $script:rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
    Start-Sleep -Milliseconds 800
    $script:dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
    [bool]$verified
}

$monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=(\d+) .* work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$scale = [int]$Matches[2] / 96
$workArea = [pscustomobject]@{ Width = [int]$Matches[3]; Height = [int]$Matches[4]; Left = [int]$Matches[5]; Top = [int]$Matches[6] }
$monitorId = $Matches[7]
[void]($monitorLine -match 'bounds=(\d+)x(\d+)@(-?\d+),(-?\d+)')
$screenBounds = [pscustomobject]@{ Top = [int]$Matches[4]; Bottom = [int]$Matches[4] + [int]$Matches[2] }
$iconSize = 48
Write-Host "== $monitorName at $([int]($scale * 100))%"

$small = Join-Path $work 'Small Folder'
New-Item -ItemType Directory -Force -Path $small | Out-Null
foreach ($name in 'Quarterly financial report final version reviewed by finance.pdf', 'ThisIsAVeryLongFileNameWithoutAnySpacesAtAll_backup_2026.tar.gz', 'An extremely long document title that needs far more room than a narrow tile can ever give it.docx', 'notes.txt') {
    Set-Content -LiteralPath (Join-Path $small $name) -Value 'x'
}
$note = Join-Path $work 'note.txt'
Set-Content -LiteralPath $note -Value 'settings check'
$pastedFile = Join-Path $work 'pasted file.txt'
Set-Content -LiteralPath $pastedFile -Value 'pasted'
$pastedFolder = Join-Path $work 'Pasted Folder'
New-Item -ItemType Directory -Force -Path $pastedFolder | Out-Null
$systemNotepad = Join-Path $env:SystemRoot 'System32\notepad.exe'
$quotedApps = Join-Path $work 'Quoted Apps'
New-Item -ItemType Directory -Force -Path $quotedApps | Out-Null
$spacedProgram = Join-Path $quotedApps 'My Notepad.exe'
Copy-Item -LiteralPath $systemNotepad -Destination $spacedProgram
$config = Join-Path $work 'config.json'
@{
    log_level = 'info'
    dock      = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom' }
    items     = @(
        @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
        @{ id = 2; label = 'Small Folder'; target = @{ kind = 'folder'; path = $small; open_as = 'stack' } },
        @{ id = 3; label = 'Note'; target = @{ kind = 'file'; path = $note } }
    )
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$log = Join-Path $work 'rustdock.log'

$windowsLight = Get-WindowsAppsLight
$finalTheme = if ($windowsLight) { 'dark' } else { 'light' }
$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$rustdock = $null
$dock = [IntPtr]::Zero
try {
    Add-Check 'starts and verifies its placement' (Start-Dock)
    $startup = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 0

    Write-Host '-- context menus'
    $menu = Open-Menu 0 'Notepad'
    if ($menu) {
        $names = @('Item settings…', 'Change icon…', 'Dock settings…', 'Quit RustDock') | Where-Object { Find-Element ($Uia::FromHandle($menu)) $_ 'Button' 2 }
        Add-Check 'the item menu offers item settings, change icon, dock settings and quit' ($names.Count -eq 4) "found=$($names -join ', ')"
        Add-Check 'the item menu has no remove entry' (-not (Find-Element ($Uia::FromHandle($menu)) 'Remove from dock' 'Button' 1))
        Add-Check 'the menu takes the foreground' ([TestNative]::GetForegroundWindow() -eq $menu)
        Start-Sleep -Milliseconds 300
        Save-Window $menu 'menu-item'
        Move-PointerAway
        Start-Sleep -Milliseconds 300
        if ([TestNative]::GetForegroundWindow() -eq $menu) {
            [TestNative]::TypeKey($VK_ESCAPE)
        }
        Add-Check 'Esc closes the menu' ([bool](Wait-Until { -not (Get-ProcessWindow 'RustDock Menu') } 3))
        Start-Sleep -Milliseconds $LOWER_WAIT_MS
        Add-Check 'the dock lowers after a menu is dismissed' (Test-DockLowered)
    }

    Write-Host '-- a menu replaced by another right-click'
    $shown = Get-LogCount 'menu shown'
    $dropped = Get-LogCount 'reason="foreground changed"'
    if (Open-Menu 0 'Notepad, first of two') {
        [void](Open-Menu 0 'Notepad, over the open menu')
        $replaced = Wait-Until { (Get-LogCount 'menu shown') -ge $shown + 2 } 3
        Start-Sleep -Milliseconds 700
        Add-Check 'a right-click while a menu is open opens a new menu that stays open' ([bool]$replaced -and [bool](Get-ProcessWindow 'RustDock Menu') -and (Get-LogCount 'reason="foreground changed"') -eq $dropped) "shown=$((Get-LogCount 'menu shown') - $shown) dropped=$((Get-LogCount 'reason="foreground changed"') - $dropped)"
        Move-PointerAway
        Start-Sleep -Milliseconds 300
        if ([TestNative]::ProcessOf([TestNative]::GetForegroundWindow()) -eq $rustdock.Id) {
            [TestNative]::TypeKey($VK_ESCAPE)
        }
        [void](Wait-Until { -not (Get-ProcessWindow 'RustDock Menu') } 3)
        $later = Open-Menu 0 'Notepad, after the replaced menu'
        Start-Sleep -Milliseconds 700
        Add-Check 'the next right-click still opens a menu that stays open' ([bool]$later -and [bool](Get-ProcessWindow 'RustDock Menu') -and (Get-LogCount 'reason="foreground changed"') -eq $dropped) "shown=$((Get-LogCount 'menu shown') - $shown)"
        Move-PointerAway
        Start-Sleep -Milliseconds 300
        if ([TestNative]::ProcessOf([TestNative]::GetForegroundWindow()) -eq $rustdock.Id) {
            [TestNative]::TypeKey($VK_ESCAPE)
        }
        [void](Wait-Until { -not (Get-ProcessWindow 'RustDock Menu') } 3)
    }

    $menu = Open-Menu 0 'Notepad'
    if ($menu) {
        Move-PointerAway
        [void](Invoke-MenuEntry $menu 'Item settings…')
        $settings = Wait-Until { Get-ProcessWindow 'RustDock Settings' } 8
        Add-Check '"Item settings" opens the settings window' ([bool]$settings)
        Start-Sleep -Milliseconds $LOWER_WAIT_MS
        Add-Check 'the dock lowers after a menu entry is chosen' (Test-DockLowered)
    }

    if ($settings) {
        $root = $Uia::FromHandle($settings)
        Write-Host '-- item editor'
        $label = Find-Element $root 'Label' 'Edit'
        $labelValue = if ($label) { (Get-Pattern $label ([System.Windows.Automation.ValuePattern]::Pattern)).Current.Value }
        Add-Check 'the editor opens on the clicked item' ($labelValue -eq 'Notepad') "label='$labelValue'"
        [void](Set-Text $root 'Label' 'Editor')
        [void](Set-Text $root 'Arguments' '/A')
        Add-Check 'label and arguments edits are saved' (Wait-Config { param($c) $c.items[0].label -eq 'Editor' -and $c.items[0].target.args -eq '/A' })
        Save-Window $settings 'settings-items'

        $before = (Get-Rect $dock).Right - (Get-Rect $dock).Left
        [void](Select-Choice $root $settings 'Tool to add' $PRESETS 'Recycle Bin')
        [void](Invoke-Element (Find-Element $root 'Add tool') $settings '"Add tool"')
        Add-Check 'a Windows tool preset is added after the selected item' (Wait-Config { param($c) $c.items.Count -eq 4 -and $c.items[1].label -eq 'Recycle Bin' })
        Add-Check 'adding the Recycle Bin starts watching it' ((Get-LogCount 'watching the recycle bin') -eq 1)
        Start-Sleep -Milliseconds 400
        $after = (Get-Rect $dock).Right - (Get-Rect $dock).Left
        Add-Check 'the dock grows by one tile' ($after - $before -eq [int][math]::Round($scale * ($iconSize + 2 * $TILE_PADDING + $SPACING))) "width=$before->$after"
        [void](Invoke-Element (Find-Element $root 'Move up') $settings '"Move up"')
        Add-Check 'items can be reordered' (Wait-Config { param($c) ($c.items | ForEach-Object id) -join ',' -eq '4,1,2,3' })
        [void](Invoke-Element (Find-Element $root 'Remove' 'Button') $settings '"Remove"')
        Add-Check 'items can be removed from settings' (Wait-Config { param($c) ($c.items | ForEach-Object id) -join ',' -eq '1,2,3' })
        Add-Check 'removing the Recycle Bin stops the watch' ((Get-LogCount 'recycle bin no longer watched') -eq 1)

        Write-Host '-- new items start empty'
        $pickersOpened = Get-LogCount 'file picker opened'
        $before = Get-DockWidth
        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        Add-Check 'adding a program creates an empty item' ([bool](Wait-Until { (Get-LogCount 'item added without a target') -ge 1 } 5))
        Start-Sleep -Milliseconds 700
        Add-Check 'adding a program opens no file picker' ((Get-LogCount 'file picker opened') -eq $pickersOpened -and -not (Get-Dialog))
        Add-Check 'the editor shows the new program with its default label' ((Get-Value (Find-Element $root 'Label' 'Edit')) -eq 'New program')
        $target = Find-Element $root 'Target' 'Edit'
        Add-Check 'its target is empty' ((Get-Value $target) -eq '')
        Add-Check 'the target field has the keyboard focus' ([bool]($target -and $target.Current.HasKeyboardFocus))
        Add-Check 'the editor says there is no target yet' ([bool](Find-Element $root 'No target yet' 'Text' 3))
        Save-Window $settings 'settings-new-program'
        Start-Sleep -Milliseconds 300
        Add-Check 'the dock grows by one tile for the empty item' ((Get-DockWidth) - $before -eq [int][math]::Round($scale * ($iconSize + 2 * $TILE_PADDING + $SPACING))) "width=$before->$(Get-DockWidth)"
        Start-Sleep -Milliseconds 600
        Add-Check 'the empty item is not written to the config' ((Get-Config).items.Count -eq 3)

        $launched = Get-LogCount 'launching'
        $menu = Open-Menu 1 'empty item'
        if ($menu) {
            $names = @('Item settings…', 'Change icon…', 'Dock settings…', 'Quit RustDock') | Where-Object { Find-Element ($Uia::FromHandle($menu)) $_ 'Button' 2 }
            Add-Check 'the empty item has the ordinary item menu' ($names.Count -eq 4) "found=$($names -join ', ')"
            Move-PointerAway
            Start-Sleep -Milliseconds 300
            if ([TestNative]::GetForegroundWindow() -eq $menu) {
                [TestNative]::TypeKey($VK_ESCAPE)
            }
            [void](Wait-Until { -not (Get-ProcessWindow 'RustDock Menu') } 3)
        }
        $clicks = Get-LogCount 'item has no target yet'
        if (Click-Tile 1 'empty item') {
            Add-Check 'clicking the empty tile opens its settings and launches nothing' ([bool](Wait-Until { (Get-LogCount 'item has no target yet') -gt $clicks } 3) -and (Get-LogCount 'launching') -eq $launched) "launches=$((Get-LogCount 'launching') - $launched)"
            $labelWindow = Wait-Until { Get-ProcessWindow 'RustDock Label' } 3
            $labelText = if ($labelWindow) { Find-Element ($Uia::FromHandle($labelWindow)) 'New program (no target yet)' 'Text' 2 }
            Add-Check 'the hover label says the item has no target yet' ([bool]$labelText)
        }
        Move-PointerAway

        $root = $Uia::FromHandle($settings)
        Add-Check 'a typed path is accepted by the target field' (Set-Text $root 'Target' $pastedFile)
        Add-Check 'the item is named after the pasted file and becomes a file item' (Wait-Config { param($c) $c.items.Count -eq 4 -and $c.items[1].label -eq 'pasted file' -and $c.items[1].target.kind -eq 'file' -and $c.items[1].target.path -eq $pastedFile })
        Start-Sleep -Milliseconds 300
        Add-Check 'the editor shows the new name' ((Get-Value (Find-Element $root 'Label' 'Edit')) -eq 'pasted file')
        Add-Check 'the "no target yet" warning is gone' (-not (Find-Element $root 'No target yet' 'Text' 1))
        [void](Invoke-Element (Find-Element $root 'Remove' 'Button') $settings '"Remove"')
        Add-Check 'the pasted item can be removed again' (Wait-Config { param($c) ($c.items | ForEach-Object id) -join ',' -eq '1,2,3' })

        $adds = Get-LogCount 'item added without a target'
        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        [void](Wait-Until { (Get-LogCount 'item added without a target') -gt $adds } 5)
        Start-Sleep -Milliseconds 500
        [void](Invoke-Element (Find-Element $root 'Browse for the target') $settings '"Browse for the target"')
        Add-Check 'a file chosen in the picker is accepted' (Complete-Picker $note)
        Add-Check 'the picked file names the empty program and makes it a file item' (Wait-Config { param($c) $c.items.Count -eq 4 -and $c.items[2].label -eq 'note' -and $c.items[2].target.kind -eq 'file' -and $c.items[2].target.path -eq $note })
        Start-Sleep -Milliseconds 300
        Add-Check 'the editor shows the picked path and name' ((Get-Value (Find-Element $root 'Target' 'Edit')) -eq $note -and (Get-Value (Find-Element $root 'Label' 'Edit')) -eq 'note')
        [void](Invoke-Element (Find-Element $root 'Remove' 'Button') $settings '"Remove"')
        Add-Check 'the picked item can be removed again' (Wait-Config { param($c) ($c.items | ForEach-Object id) -join ',' -eq '1,2,3' })

        $adds = Get-LogCount 'item added without a target'
        $pickersOpened = Get-LogCount 'file picker opened'
        [void](Invoke-Element (Find-Element $root 'Add folder' 'Button') $settings '"Add folder"')
        Add-Check 'adding a folder creates an empty folder item' ([bool](Wait-Until { (Get-LogCount 'item added without a target') -gt $adds } 5))
        Start-Sleep -Milliseconds 700
        Add-Check 'adding a folder opens no file picker' ((Get-LogCount 'file picker opened') -eq $pickersOpened -and -not (Get-Dialog))
        Add-Check 'the new folder has its default label and an empty target' ((Get-Value (Find-Element $root 'Label' 'Edit')) -eq 'New folder' -and (Get-Value (Find-Element $root 'Target' 'Edit')) -eq '')
        $cancelled = Get-LogCount 'file picker cancelled'
        [void](Invoke-Element (Find-Element $root 'Browse for the target') $settings '"Browse for the target"')
        $dialog = Wait-Until { Get-Dialog } 8
        Add-Check 'Browse on the empty folder opens the folder picker' ([bool]$dialog -and [TestNative]::TitleOf($dialog) -eq 'Choose the folder') "title='$(if ($dialog) { [TestNative]::TitleOf($dialog) })'"
        if ($dialog) {
            [void][TestNative]::PostMessageW($dialog, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
            [void](Wait-Until { (Get-LogCount 'file picker cancelled') -gt $cancelled } 5)
        }
        Add-Check 'a cancelled picker leaves the empty folder as it was' ((Get-Value (Find-Element $root 'Target' 'Edit')) -eq '' -and (Get-Config).items.Count -eq 3)
        [void](Invoke-Element (Find-Element $root 'Browse for the target') $settings '"Browse for the target"')
        Add-Check 'a folder chosen in the picker is accepted' (Complete-Picker $pastedFolder)
        Add-Check 'the picked folder names the empty folder item and keeps it a folder' (Wait-Config { param($c) $c.items.Count -eq 4 -and $c.items[3].label -eq 'Pasted Folder' -and $c.items[3].target.kind -eq 'folder' -and $c.items[3].target.path -eq $pastedFolder })
        [void](Invoke-Element (Find-Element $root 'Remove' 'Button') $settings '"Remove"')
        Add-Check 'the picked folder can be removed again' (Wait-Config { param($c) ($c.items | ForEach-Object id) -join ',' -eq '1,2,3' })

        Write-Host '-- quoted paths stay as typed'
        $quotedNotepad = '"' + $systemNotepad + '"'
        $adds = Get-LogCount 'item added without a target'
        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        [void](Wait-Until { (Get-LogCount 'item added without a target') -gt $adds } 5)
        Start-Sleep -Milliseconds 700
        Add-Check 'a pasted quoted path is accepted by the target field' (Set-Text $root 'Target' $quotedNotepad)
        Start-Sleep -Milliseconds 1500
        Test-KeptAsTyped $root 'a pasted quoted program path' $quotedNotepad 'notepad' $false
        Save-Window $settings 'settings-quoted-path'
        $quotedIndex = [array]::IndexOf(@((Get-Config).items | ForEach-Object label), 'notepad')
        [void][TestNative]::PostMessageW($settings, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        Add-Check 'the settings window closes with the quoted item in place' ([bool](Wait-Until { -not (Get-ProcessWindow 'RustDock Settings') } 3))
        Start-Sleep -Milliseconds $LOWER_WAIT_MS
        $menu = Open-Menu $quotedIndex 'the quoted item'
        if ($menu) {
            Move-PointerAway
            [void](Invoke-MenuEntry $menu 'Item settings…')
        }
        $settings = Wait-Until { Get-ProcessWindow 'RustDock Settings' } 8
        Add-Check 'the quoted item''s settings reopen' ([bool]$settings)
        if (-not $settings) { throw 'the settings window did not reopen' }
        Start-Sleep -Milliseconds 700
        $root = $Uia::FromHandle($settings)
        Test-KeptAsTyped $root 'the quoted path after reopening the settings' $quotedNotepad 'notepad' $false
        Remove-SelectedItem $root $settings 'the pasted quoted item'

        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        [void](Wait-Until { (Get-LogCount 'item added without a target') -gt $adds + 1 } 5)
        Start-Sleep -Milliseconds 700
        $spacedTyped = ' "' + $spacedProgram + '" '
        $startFolder = '"' + $quotedApps + '"'
        Add-Check 'a quoted path with spaces and a quoted start folder are accepted' ((Set-Text $root 'Target' $spacedTyped) -and (Set-Text $root 'Start in' $startFolder))
        Start-Sleep -Milliseconds 1500
        Test-KeptAsTyped $root 'a quoted path with spaces inside and around it' $spacedTyped 'My Notepad' $false
        Add-Check 'the quoted start folder stays in its field exactly as typed' ((Get-Value (Find-Element $root 'Start in' 'Edit')) -ceq $startFolder)
        Add-Check 'the quoted start folder is written to config.json verbatim' ((Get-Content -LiteralPath $config -Raw).Contains('"working_dir": ' + (ConvertTo-JsonString $startFolder)))
        Remove-SelectedItem $root $settings 'the quoted item with spaces'

        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        [void](Wait-Until { (Get-LogCount 'item added without a target') -gt $adds + 2 } 5)
        Start-Sleep -Milliseconds 700
        $quotedGone = '"' + (Join-Path $work 'no such folder\gone.exe') + '"'
        Add-Check 'a quoted path that does not exist is accepted' (Set-Text $root 'Target' $quotedGone)
        Start-Sleep -Milliseconds 1500
        Test-KeptAsTyped $root 'a quoted path that does not exist' $quotedGone 'gone' $true
        Remove-SelectedItem $root $settings 'the quoted item that does not exist'

        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        [void](Wait-Until { (Get-LogCount 'item added without a target') -gt $adds + 3 } 5)
        Start-Sleep -Milliseconds 700
        $target = Find-Element $root 'Target' 'Edit'
        $typingReady = [bool]($target -and $target.Current.HasKeyboardFocus -and [TestNative]::GetForegroundWindow() -eq $settings)
        Add-Check 'the target field has the keyboard focus before typing' $typingReady
        if ($typingReady) {
            $untilExtension = $quotedNotepad.Substring(0, $quotedNotepad.Length - 5)
            [TestNative]::TypeText($untilExtension, 40)
            Start-Sleep -Milliseconds 1500
            Add-Check 'a half-typed quoted path stays in the field after the commit' ((Get-Value (Find-Element $root 'Target' 'Edit')) -ceq $untilExtension) "shown=<$(Get-Value (Find-Element $root 'Target' 'Edit'))>"
            [TestNative]::TypeText($quotedNotepad.Substring($untilExtension.Length), 40)
            Start-Sleep -Milliseconds 1500
            Test-KeptAsTyped $root 'a quoted path typed character by character' $quotedNotepad 'notepad' $false
        }
        Remove-SelectedItem $root $settings 'the typed quoted item'

        Write-Host '-- dock settings'
        [void](Invoke-Element (Find-Element $root 'Dock' 'TabItem') $settings 'the Dock tab')
        Start-Sleep -Milliseconds 400
        $root = $Uia::FromHandle($settings)
        [void](Set-Number $root 'Icon size' 64)
        $iconSize = 64
        Add-Check 'the icon size is saved' (Wait-Config { param($c) $c.dock.icon_size -eq 64 })
        Start-Sleep -Milliseconds 500
        $height = (Get-Rect $dock).Bottom - (Get-Rect $dock).Top
        Add-Check 'the dock resizes live' ($height -eq [int][math]::Round($scale * (64 + 2 * $TILE_PADDING + 2 * $DOCK_PADDING))) "height=$height"
        $applied = Get-LogCount 'dock settings changed'
        [void](Type-Number $root $settings 'Trigger thickness' '60' $VK_TAB)
        Add-Check 'a typed trigger thickness past the old cap is saved on Tab' (Wait-Config { param($c) $c.dock.trigger_thickness -eq 60 })
        Add-Check 'typing applies once, not per digit' ((Get-LogCount 'dock settings changed') - $applied -eq 1 -and (Get-LogCount 'trigger_thickness: 6,') -eq 0) "applies=$((Get-LogCount 'dock settings changed') - $applied)"
        Add-Check 'the trigger region follows the typed thickness' ([bool](Wait-Until { (Select-String -Path $log -Pattern 'trigger armed region=\d+x60@' -Quiet) } 3))
        [void](Type-Number $root $settings 'Stack size limit' '99999' $VK_RETURN)
        Add-Check 'an out-of-range number is clamped on Enter' (Wait-Config { param($c) $c.stack.max_items -eq 5000 })
        $shown = (Get-Pattern (Find-Element $root 'Stack size limit' 'Spinner') ([System.Windows.Automation.RangeValuePattern]::Pattern)).Current.Value
        Add-Check 'the field shows the clamped value' ($shown -eq 5000) "shown=$shown"
        [void](Invoke-Element (Find-Element $root 'Show hidden files in stacks' 'Button') $settings 'the hidden files switch')
        Add-Check 'stack options are saved' (Wait-Config { param($c) $c.stack.show_hidden -eq $true })
        Add-Check 'the name lines field is on the Dock page and starts at the default of 1' ((Get-Pattern (Find-Element $root 'Name lines in stacks' 'Spinner') ([System.Windows.Automation.RangeValuePattern]::Pattern)).Current.Value -eq 1)
        [void](Type-Number $root $settings 'Name lines in stacks' '9' $VK_RETURN)
        Add-Check 'an out-of-range name line count is clamped on Enter' (Wait-Config { param($c) $c.stack.name_lines -eq 5 })
        $shown = (Get-Pattern (Find-Element $root 'Name lines in stacks' 'Spinner') ([System.Windows.Automation.RangeValuePattern]::Pattern)).Current.Value
        Add-Check 'the name lines field shows the clamped value' ($shown -eq 5) "shown=$shown"
        Test-StackNameLines 5 1
        [void](Set-Number $root 'Name lines in stacks' 2)
        Add-Check 'the name lines are saved' (Wait-Config { param($c) $c.stack.name_lines -eq 2 })
        Test-StackNameLines 2 1
        [void](Select-Choice $root $settings 'Labels' $LABEL_MODES 'Never')
        Add-Check 'the label mode is saved' (Wait-Config { param($c) $c.dock.labels -eq 'never' })
        [void](Select-Choice $root $settings 'Edge' $EDGES 'Right')
        Add-Check 'the edge can be changed' (Wait-Config { param($c) $c.dock.edge -eq 'right' })
        $hint = Find-Element $root 'This edge borders another monitor, so the pointer won''t stop at it and the dock is harder to bring up.' 'Text' 3
        Add-Check 'a hint warns about an edge shared with another monitor' ([bool]$hint)
        Start-Sleep -Milliseconds 300
        Save-Window $settings 'settings-dock'
        [void](Select-Choice $root $settings 'Edge' $EDGES 'Top')
        Add-Check 'the dock moves to the new edge' ((Wait-Config { param($c) $c.dock.edge -eq 'top' }) -and [bool](Wait-Until { (Get-Rect $dock).Top -eq $workArea.Top } 3)) "dock_top=$((Get-Rect $dock).Top) work_top=$($workArea.Top)"

        Write-Host '-- appearance'
        $windowsChoice = if ($windowsLight) { 'Light' } else { 'Dark' }
        $oppositeChoice = if ($windowsLight) { 'Dark' } else { 'Light' }
        $windowsTone = $windowsChoice.ToLower()
        $oppositeTone = $oppositeChoice.ToLower()
        Write-Host "    Windows app mode: $windowsTone, the forced theme to look at: $oppositeTone"
        $themeValue = Get-Value (Find-Element $root 'Theme' 'ComboBox')
        $frameSwitch = Get-Pattern (Find-Element $root 'Dock frame' 'Button') ([System.Windows.Automation.TogglePattern]::Pattern)
        Add-Check 'the theme starts on System and the dock frame starts off' ($themeValue -eq 'System' -and $frameSwitch -and $frameSwitch.Current.ToggleState -eq 'Off') "theme=$themeValue frame=$(if ($frameSwitch) { $frameSwitch.Current.ToggleState })"
        $look = Get-WindowTone $settings
        Add-Check 'the settings page follows Windows with Theme System' (($(if ($look.Page -gt 0.5) { 'light' } else { 'dark' }) -eq $windowsTone)) "page_luma=$($look.Page)"
        Write-Host "    title bar with Theme System: luma=$($look.Bar)"
        Test-DockPlate 'frame off' 'none' 'dock-unframed'
        Test-SettingsTheme $root $settings $windowsChoice $windowsTone "settings-theme-$windowsTone"
        Test-SettingsTheme $root $settings $oppositeChoice $oppositeTone "settings-theme-$oppositeTone-forced"
        $unframedRect = Get-Rect $dock
        [void](Invoke-Element (Find-Element $root 'Dock frame' 'Button') $settings 'the Dock frame switch')
        Add-Check 'the dock frame is saved' (Wait-Config { param($c) $c.dock.framed -eq $true })
        Test-DockPlate "frame on, Theme $oppositeChoice" $oppositeTone "dock-frame-$oppositeTone"
        Test-SettingsTheme $root $settings $windowsChoice $windowsTone "settings-theme-$windowsTone-framed"
        Test-DockPlate "frame on, Theme $windowsChoice" $windowsTone "dock-frame-$windowsTone"
        Test-SettingsTheme $root $settings 'System' $windowsTone 'settings-theme-system-framed'
        Test-DockPlate 'frame on, Theme System' $windowsTone 'dock-frame-system'
        Test-SettingsTheme $root $settings $oppositeChoice $oppositeTone "settings-theme-$oppositeTone-final"
        Test-DockPlate "frame on, Theme $oppositeChoice again" $oppositeTone "dock-frame-$oppositeTone-final"
        $framedRect = Get-Rect $dock
        Add-Check 'the frame changes nothing about the dock window rectangle' ($framedRect.Left -eq $unframedRect.Left -and $framedRect.Top -eq $unframedRect.Top -and $framedRect.Right -eq $unframedRect.Right -and $framedRect.Bottom -eq $unframedRect.Bottom) ("unframed={0},{1}-{2},{3} framed={4},{5}-{6},{7}" -f $unframedRect.Left, $unframedRect.Top, $unframedRect.Right, $unframedRect.Bottom, $framedRect.Left, $framedRect.Top, $framedRect.Right, $framedRect.Bottom)

        Write-Host '-- export and import'
        $exportPath = Join-Path $work 'exported config.json'
        $backupPath = Join-Path $work 'config.before-import.json'
        $savedText = Get-Content -LiteralPath $config -Raw
        $savedIconSize = $iconSize
        $autostartSwitch = Get-Pattern (Find-Element $root 'Start with Windows' 'Button') ([System.Windows.Automation.TogglePattern]::Pattern)
        $autostartBefore = if ($autostartSwitch) { $autostartSwitch.Current.ToggleState }
        $transferButtons = @((Find-Element $root 'Export configuration…' 'Button'), (Find-Element $root 'Import configuration…' 'Button'))
        Add-Check 'the settings sidebar has export and import buttons' (-not ($transferButtons -contains $null))
        Save-Window $settings 'settings-sidebar-configuration'

        $dialog = Open-TransferDialog $root $settings 'Export configuration…'
        $title = if ($dialog) { [TestNative]::TitleOf($dialog) }
        Add-Check 'Export configuration opens a save dialog' ($title -eq 'Export configuration') "title='$title'"
        if ($dialog) {
            $box = Get-Rect $dialog
            $centerX = ($box.Left + $box.Right) / 2
            $centerY = ($box.Top + $box.Bottom) / 2
            Add-Check 'the save dialog opens on the dock''s monitor' ($centerX -ge $workArea.Left -and $centerX -le $workArea.Left + $workArea.Width -and $centerY -ge $workArea.Top -and $centerY -le $workArea.Top + $workArea.Height) "center=$centerX,$centerY"
            Add-Check 'a cancelled export closes the dialog without a panic' ((Close-TransferDialog $dialog) -and -not $rustdock.HasExited -and (Get-LogCount 'panicked') -eq 0)
        }
        Add-Check 'a cancelled export writes nothing and says nothing' (-not (Test-Path -LiteralPath $exportPath) -and -not (Find-StatusText $root $settings 'Exported*' 1))

        $dialog = Open-TransferDialog $root $settings 'Export configuration…'
        Add-Check 'a path typed into the save dialog is accepted' ([bool]$dialog -and (Complete-Picker $exportPath))
        Add-Check 'the export writes the file' ([bool](Wait-Until { Test-Path -LiteralPath $exportPath } 5))
        $exportedText = if (Test-Path -LiteralPath $exportPath) { Get-Content -LiteralPath $exportPath -Raw }
        Add-Check 'the exported file is what the normal save writes' ($exportedText -eq $savedText) "exported=$($exportedText.Length) saved=$($savedText.Length)"
        Add-Check 'the settings window reports the export' ([bool](Find-StatusText $root $settings ([WildcardPattern]::Escape("Exported the configuration to $exportPath.")) 5))
        Add-Check 'no temporary file is left next to the export' (-not (Test-Path -LiteralPath "$exportPath.tmp") -and -not (Test-Path -LiteralPath ([IO.Path]::ChangeExtension($exportPath, 'json.tmp'))))

        $dialog = Open-TransferDialog $root $settings 'Import configuration…'
        $title = if ($dialog) { [TestNative]::TitleOf($dialog) }
        Add-Check 'Import configuration opens an open dialog' ($title -eq 'Import configuration') "title='$title'"
        if ($dialog) {
            Add-Check 'a cancelled import closes the dialog without a panic' ((Close-TransferDialog $dialog) -and -not $rustdock.HasExited -and (Get-LogCount 'panicked') -eq 0)
        }
        Add-Check 'a cancelled import changes nothing' ((Get-Content -LiteralPath $config -Raw) -eq $savedText -and -not (Test-Path -LiteralPath $backupPath))

        $corrupt = Join-Path $work 'corrupt.json'
        Set-Content -LiteralPath $corrupt -Value '{ this is not json'
        Test-RejectedImport $root $settings 'a corrupt file' $corrupt 'Nothing was imported. The file is not a valid JSON configuration*'
        $wrong = $exportedText | ConvertFrom-Json
        $wrong.dock.edge = 'sideways'
        $wrongPath = Join-Path $work 'wrong types.json'
        $wrong | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $wrongPath
        Test-RejectedImport $root $settings 'a file with a value of the wrong type' $wrongPath 'Nothing was imported. The "dock" section is not valid*'
        $newer = $exportedText | ConvertFrom-Json
        $newer.version = 2
        $newerPath = Join-Path $work 'newer version.json'
        $newer | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $newerPath
        Test-RejectedImport $root $settings 'a file from a newer version' $newerPath 'Nothing was imported. The file was written by a newer version of RustDock*'
        $unrelated = Join-Path $work 'unrelated.json'
        Set-Content -LiteralPath $unrelated -Value '{ "name": "something else", "scripts": {} }'
        Test-RejectedImport $root $settings 'a JSON file without RustDock settings' $unrelated 'Nothing was imported. The file holds no RustDock settings.'
        Save-Window $settings 'settings-import-rejected'
        Add-Check 'the dock still sits on its edge after the rejected files' ((Get-Rect $dock).Top -eq $workArea.Top)

        $changed = $exportedText | ConvertFrom-Json
        $changed.dock.edge = 'bottom'
        $changed.dock.icon_size = 40
        $changed.dock.labels = 'hover'
        $changed.stack.max_items = 99999
        $changed.stack.show_hidden = $false
        $changed.items = @(
            [pscustomobject]@{ id = 11; label = 'Imported Notepad'; target = [pscustomobject]@{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
            [pscustomobject]@{ id = 12; label = 'Imported Folder'; target = [pscustomobject]@{ kind = 'folder'; path = $small; open_as = 'stack' } },
            [pscustomobject]@{ id = 13; label = 'Blank'; target = [pscustomobject]@{ kind = 'file'; path = '' } }
        )
        $changedPath = Join-Path $work 'changed settings.json'
        $changed | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $changedPath
        Add-Check 'a modified file is accepted by the open dialog' (Import-ConfigFile $root $settings $changedPath)
        Add-Check 'the import is saved through the normal path' (Wait-Config { param($c) $c.dock.edge -eq 'bottom' -and $c.dock.icon_size -eq 40 -and $c.dock.labels -eq 'hover' -and $c.stack.max_items -eq 5000 -and $c.stack.name_lines -eq 2 -and -not $c.stack.show_hidden -and ((($c.items | ForEach-Object id) -join ',') -eq '11,12') -and $c.items[1].label -eq 'Imported Folder' })
        $iconSize = 40
        $expectedHeight = [int][math]::Round($scale * (40 + 2 * $TILE_PADDING + 2 * $DOCK_PADDING))
        $expectedWidth = [int][math]::Round($scale * (2 * (40 + 2 * $TILE_PADDING) + $SPACING + 2 * $DOCK_PADDING))
        $live = Wait-Until {
            $rect = Get-Rect $dock
            ($rect.Bottom - $rect.Top) -eq $expectedHeight -and [math]::Abs(($rect.Right - $rect.Left) - $expectedWidth) -le 2 -and [math]::Abs($rect.Bottom - ($workArea.Top + $workArea.Height)) -le 1
        } 5
        $rect = Get-Rect $dock
        Add-Check 'the imported layout is applied to the dock live' ([bool]$live) ("dock={0}x{1} bottom={2} expected={3}x{4} work_bottom={5}" -f ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top), $rect.Bottom, $expectedWidth, $expectedHeight, ($workArea.Top + $workArea.Height))
        Add-Check 'the import reports the file, the backup and the adjustments' ([bool](Find-StatusText $root $settings 'Imported changed settings.json. The previous configuration is kept as config.before-import.json. 2 values in the file were adjusted*' 5))
        Add-Check 'the previous config was kept next to the config file' ((Test-Path -LiteralPath $backupPath) -and (Get-Content -LiteralPath $backupPath -Raw) -eq $savedText)
        $iconField = Find-Element $root 'Icon size' 'Spinner'
        $shownSize = if ($iconField) { (Get-Pattern $iconField ([System.Windows.Automation.RangeValuePattern]::Pattern)).Current.Value }
        Add-Check 'the settings form shows the imported values' ($shownSize -eq 40 -and (Get-Value (Find-Element $root 'Edge' 'ComboBox')) -eq 'Bottom') "icon_size=$shownSize"
        Save-Window $settings 'settings-import-done'
        [void](Invoke-Element (Find-Element $root 'Items' 'TabItem') $settings 'the Items tab')
        Start-Sleep -Milliseconds 400
        $root = $Uia::FromHandle($settings)
        Add-Check 'the item list shows the imported items' ([bool](Find-Element $root 'Imported Folder' 'ListItem' 3) -and [bool](Find-Element $root 'Imported Notepad' 'ListItem' 3))
        [void](Invoke-Element (Find-Element $root 'Dock' 'TabItem') $settings 'the Dock tab')
        Start-Sleep -Milliseconds 400
        $root = $Uia::FromHandle($settings)

        $changed.dock.monitor = [pscustomobject]@{ device_path = '\\?\DISPLAY#ZZZ0000#1&0&UID0'; name = 'Ghost Monitor' }
        $ghostPath = Join-Path $work 'ghost monitor.json'
        $changed | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $ghostPath
        $fallbacks = Get-LogCount 'matched=Primary'
        Add-Check 'a file naming a monitor that is not connected is accepted' (Import-ConfigFile $root $settings $ghostPath)
        Add-Check 'the missing monitor stays in the config' (Wait-Config { param($c) $c.dock.monitor.name -eq 'Ghost Monitor' -and $c.dock.monitor.device_path -eq '\\?\DISPLAY#ZZZ0000#1&0&UID0' })
        Add-Check 'the dock falls back to the primary monitor' ([bool](Wait-Until { (Get-LogCount 'matched=Primary') -gt $fallbacks } 5))
        Add-Check 'the import says the monitor is not connected' ([bool](Find-StatusText $root $settings 'Imported ghost monitor.json.*The monitor in the file is not connected*' 5))
        Add-Check 'the monitor choice lists the missing monitor' ((Get-Value (Find-Element $root 'Monitor' 'ComboBox')) -eq 'Ghost Monitor (not connected)')
        Add-Check 'the backup now holds the config that was replaced last' ((Get-Content -LiteralPath $backupPath -Raw | ConvertFrom-Json).dock.monitor.device_path -eq $monitorId)

        Add-Check 'the exported file is accepted again' (Import-ConfigFile $root $settings $exportPath)
        Add-Check 'importing the export restores the saved config exactly' ([bool](Wait-Until { (Get-Content -LiteralPath $config -Raw) -eq $savedText } 5))
        $iconSize = $savedIconSize
        $restoredHeight = [int][math]::Round($scale * ($savedIconSize + 2 * $TILE_PADDING + 2 * $DOCK_PADDING))
        $restored = Wait-Until { $current = Get-Rect $dock; $current.Top -eq $workArea.Top -and ($current.Bottom - $current.Top) -eq $restoredHeight } 5
        $rect = Get-Rect $dock
        Add-Check 'the dock is back on its monitor and edge' ([bool]$restored) ("dock={0},{1}-{2},{3}" -f $rect.Left, $rect.Top, $rect.Right, $rect.Bottom)
        Add-Check 'the settings form shows the restored monitor' ((Get-Value (Find-Element $root 'Monitor' 'ComboBox')) -like "$monitorName*")
        $autostartSwitch = Get-Pattern (Find-Element $root 'Start with Windows' 'Button') ([System.Windows.Automation.TogglePattern]::Pattern)
        Add-Check 'importing never changes Start with Windows' ($autostartSwitch -and $autostartSwitch.Current.ToggleState -eq $autostartBefore) "before=$autostartBefore after=$(if ($autostartSwitch) { $autostartSwitch.Current.ToggleState })"
        Save-Window $settings 'settings-import-restored'

        Write-Host '-- file pickers'
        [void](Invoke-Element (Find-Element $root 'Items' 'TabItem') $settings 'the Items tab')
        Start-Sleep -Milliseconds 400
        $root = $Uia::FromHandle($settings)
        [void](Invoke-Element (Find-Element $root 'Editor' 'ListItem') $settings 'the Editor item')
        Start-Sleep -Milliseconds 300
        Test-PickerSurvives 'Browse' { [void](Invoke-Element (Find-Element $root 'Browse for the target') $settings '"Browse for the target"') }
        $menu = Open-Menu 1 'Small Folder'
        if ($menu) {
            Move-PointerAway
            Test-PickerSurvives '"Change icon"' { [void](Invoke-MenuEntry $menu 'Change icon…') }
        }
        Start-Sleep -Milliseconds $LOWER_WAIT_MS
        Add-Check 'the dock is not left raised after the pickers' (Test-DockLowered)

        $menu = Open-Menu 2 'Note'
        if ($menu) {
            Move-PointerAway
            [void](Invoke-MenuEntry $menu 'Dock settings…')
            $dockTab = Find-Element $root 'Dock' 'TabItem'
            $selection = if ($dockTab) { Get-Pattern $dockTab ([System.Windows.Automation.SelectionItemPattern]::Pattern) }
            Add-Check '"Dock settings" shows the Dock page' ([bool](Wait-Until { $selection -and $selection.Current.IsSelected } 3))
        }
        [void](Invoke-Element (Find-Element $root 'Items' 'TabItem') $settings 'the Items tab')
        Start-Sleep -Milliseconds 400
        $root = $Uia::FromHandle($settings)
        [void](Invoke-Element (Find-Element $root 'Note' 'ListItem') $settings 'the Note item')
        Start-Sleep -Milliseconds 300
        [void](Invoke-Element (Find-Element $root 'Remove' 'Button') $settings '"Remove"')
        Add-Check 'the item picked in the list is removed' (Wait-Config { param($c) ($c.items | ForEach-Object id) -join ',' -eq '1,2' })
        $slimWidth = Get-DockWidth
        [void](Invoke-Element (Find-Element $root 'Add program or file' 'Button') $settings '"Add program or file"')
        [void](Wait-Until { (Get-DockWidth) -gt $slimWidth } 3)
        Add-Check 'an empty item left unfilled is still on the dock while settings are open' ((Get-DockWidth) -gt $slimWidth) "width=$slimWidth->$(Get-DockWidth)"
        [void][TestNative]::PostMessageW($settings, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        Add-Check 'the settings window closes' ([bool](Wait-Until { -not (Get-ProcessWindow 'RustDock Settings') } 3))
        Add-Check 'closing the settings discards the item that never got a target' ([bool](Wait-Until { (Get-DockWidth) -eq $slimWidth } 3) -and (Get-LogCount 'items still without a target discarded') -eq 1) "width=$(Get-DockWidth) expected=$slimWidth"
        Start-Sleep -Milliseconds 500
        Add-Check 'the discarded item never reached the config' ((Get-Config).items.Count -eq 2)
        $samples = [System.Collections.Generic.List[object]]::new()
        $placements = [System.Collections.Generic.List[string]]::new()
        $offCenter = [System.Collections.Generic.List[string]]::new()
        $taskbarButtons = 0
        for ($round = 1; $round -le 3; $round++) {
            $menu = Open-Menu 0 'Editor'
            if (-not $menu) { break }
            Move-PointerAway
            $cancelled = Get-LogCount 'file picker cancelled'
            [void](Invoke-MenuEntry $menu 'Change icon…')
            $dialog = Wait-Until { Get-Dialog } 8
            if (-not $dialog) { break }
            Start-Sleep -Milliseconds 300
            $pickerRect = Get-Rect $dialog
            $pickerWidth = $pickerRect.Right - $pickerRect.Left
            $pickerHeight = $pickerRect.Bottom - $pickerRect.Top
            $placements.Add(('{0}x{1}@{2},{3}' -f $pickerWidth, $pickerHeight, $pickerRect.Left, $pickerRect.Top))
            $centerLeft = $workArea.Left + [math]::Floor([math]::Max(0, $workArea.Width - $pickerWidth) / 2)
            $centerTop = $workArea.Top + [math]::Floor([math]::Max(0, $workArea.Height - $pickerHeight) / 2)
            if ([math]::Abs($pickerRect.Left - $centerLeft) -gt 1 -or [math]::Abs($pickerRect.Top - $centerTop) -gt 1) {
                $offCenter.Add("round $round expected $centerLeft,$centerTop")
            }
            if ([TestNative]::GetWindowLong($dialog, $GWL_EXSTYLE) -band $WS_EX_APPWINDOW) { $taskbarButtons++ }
            [void][TestNative]::PostMessageW($dialog, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
            [void](Wait-Until { (Get-LogCount 'file picker cancelled') -gt $cancelled } 5)
            Start-Sleep -Seconds 1
            $samples.Add((& (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 0))
        }
        Add-Check 'the menu picker opens centered on the dock''s monitor' ($placements.Count -eq 3 -and $offCenter.Count -eq 0) "rects=$($placements -join ' ') $($offCenter -join '; ')"
        Add-Check 'the menu picker keeps its size from one opening to the next' ($placements.Count -eq 3 -and @($placements | ForEach-Object { $_ -replace '@.*$', '' } | Sort-Object -Unique).Count -eq 1)
        Add-Check 'the menu picker has a taskbar button' ($taskbarButtons -eq 3) "app_windows=$taskbarButtons"
        $first = $samples[0]
        $last = $samples[$samples.Count - 1]
        Add-Check 'repeated picker use does not grow GDI or USER objects' ($samples.Count -eq 3 -and $last.GdiObjects -le $first.GdiObjects + 1 -and $last.UserObjects -le $first.UserObjects + 1) "rounds=$($samples.Count) gdi=$($first.GdiObjects)->$($last.GdiObjects) user=$($first.UserObjects)->$($last.UserObjects) private_mb=$($first.PrivateBytesMB)->$($last.PrivateBytesMB)"
        Start-Sleep -Seconds 1
        $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 10
        Add-Check 'idle CPU and wakeups return to zero after settings and file pickers' ([bool]$idle.IdleOk) "cpu_ms=$($idle.CpuMs) wakeups=$($idle.OtherSwitchesPerSec) input_wakeups=$($idle.InputSwitchesPerSec) cursor_moved=$($idle.CursorMoved) threads=$($startup.Threads)->$($idle.Threads) gdi=$($startup.GdiObjects)->$($idle.GdiObjects) user=$($startup.UserObjects)->$($idle.UserObjects) private_mb=$($startup.PrivateBytesMB)->$($idle.PrivateBytesMB)"
    }

    Write-Host '-- quit and restart'
    $menu = Open-Menu -1 'background'
    if ($menu) {
        [void](Invoke-MenuEntry $menu 'Quit RustDock')
        Add-Check '"Quit RustDock" ends the process' ([bool](Wait-Until { $rustdock.HasExited } 5)) "exit_code=$(if ($rustdock.HasExited) { $rustdock.ExitCode })"
    }
    if (-not $rustdock.HasExited) { Stop-Process -Id $rustdock.Id -Force; Start-Sleep -Milliseconds 500 }
    $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
    Add-Check 'no warnings, errors or panics in the first run' ($problems.Count -eq 0) (($problems | Select-Object -First 3) -join ' | ')

    $log = Join-Path $work 'rustdock-restart.log'
    Add-Check 'restarts with the saved config' (Start-Dock)
    $saved = Get-Config
    $rect = Get-Rect $dock
    Add-Check 'every edit survived the restart' (
        $saved.dock.edge -eq 'top' -and $saved.dock.icon_size -eq 64 -and $saved.stack.show_hidden -and $saved.stack.name_lines -eq 2 -and $saved.dock.labels -eq 'never' -and
        $saved.items[0].label -eq 'Editor' -and $saved.items[0].target.args -eq '/A' -and $saved.items.Count -eq 2 -and
        $saved.theme -eq $finalTheme -and $saved.dock.framed -eq $true) "edge=$($saved.dock.edge) icon=$($saved.dock.icon_size) items=$($saved.items.Count) theme=$($saved.theme) framed=$($saved.dock.framed)"
    Test-DockPlate "restarted with Theme $finalTheme" $finalTheme "dock-frame-restarted-$finalTheme"
    Add-Check 'the restarted dock uses the saved layout' ($rect.Top -eq $workArea.Top -and ($rect.Bottom - $rect.Top) -eq [int][math]::Round($scale * (64 + 2 * $TILE_PADDING + 2 * $DOCK_PADDING))) ("dock={0},{1}-{2},{3}" -f $rect.Left, $rect.Top, $rect.Right, $rect.Bottom)
}
catch {
    Add-Check 'settings check' $false "$_"
}
finally {
    foreach ($title in 'RustDock Settings', 'RustDock Menu') {
        if ($rustdock -and -not $rustdock.HasExited) {
            $window = Get-ProcessWindow $title
            if ($window) { [void][TestNative]::PostMessageW($window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero) }
        }
    }
    if ($null -ne $rustdock -and -not $rustdock.HasExited) {
        Stop-Process -Id $rustdock.Id -Force
    }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
