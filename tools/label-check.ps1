param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [string] $MonitorList = '0'
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\label-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName System.Drawing
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$VK_ESCAPE = 0x1B
$TILE_PADDING = 2
$DOCK_PADDING = 8
$SPACING = 8
$ICON = 48
$LABEL_TITLE = 'RustDock Label'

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
        Start-Sleep -Milliseconds 40
    }
    $null
}

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Get-ProcessWindow([string] $Title) {
    $window = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', $Title)
    if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } else { $null }
}

function Get-LastLabelText {
    $line = Select-String -Path $log -Pattern 'label shown' | Select-Object -Last 1
    if ($line -and $line.Line -match 'text=(.+?) bounds=') { $Matches[1] } else { '' }
}

function Save-Region([int] $Left, [int] $Top, [int] $Right, [int] $Bottom, [string] $Name) {
    $bitmap = [System.Drawing.Bitmap]::new($Right - $Left, $Bottom - $Top)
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

function Get-TileCenter([int] $Index) {
    $rect = Get-Rect $dock
    $step = $Index * ($ICON + 2 * $TILE_PADDING + $SPACING)
    [pscustomobject]@{
        X = $rect.Left + [int][math]::Round($scale * ($DOCK_PADDING + $step + $TILE_PADDING + $ICON / 2))
        Y = [int](($rect.Top + $rect.Bottom) / 2)
    }
}

function Enter-Dock {
    $tile = Get-TileCenter 0
    [TestNative]::MovePointer($tile.X, $screenBottom - 1)
    [void](Wait-Until { [TestNative]::RootWindowAt($tile.X, $tile.Y) -eq $dock } 2)
}

function Move-Away {
    [TestNative]::MovePointer($workArea.Left + [int](($workArea.Right - $workArea.Left) / 2), $workArea.Top + 200)
}

function Test-Hover([int] $Index, [string] $Expected, [string] $What) {
    $tile = Get-TileCenter $Index
    [TestNative]::MovePointer($tile.X, $tile.Y)
    $shown = Wait-Until { (Get-ProcessWindow $LABEL_TITLE) -and (Get-LastLabelText) -eq $Expected } 3
    $label = Get-ProcessWindow $LABEL_TITLE
    if (-not ($shown -and $label)) {
        Add-Check "hovering $What shows its label" $false "last='$(Get-LastLabelText)'"
        return $null
    }
    Start-Sleep -Milliseconds 250
    $rect = Get-Rect $label
    $dockRect = Get-Rect $dock
    $centerX = ($rect.Left + $rect.Right) / 2
    $inside = $rect.Left -ge $workArea.Left -and $rect.Right -le $workArea.Right -and $rect.Top -ge $workArea.Top
    Add-Check "hovering $What shows '$Expected' above its tile" ($rect.Bottom -le $dockRect.Top -and [math]::Abs($centerX - $tile.X) -le 2 -and $inside) ("label={0},{1}-{2},{3} tile_x={4} dock_top={5}" -f $rect.Left, $rect.Top, $rect.Right, $rect.Bottom, $tile.X, $dockRect.Top)
    Add-Check "the $What label is not under the pointer and took no focus" (-not ($tile.X -ge $rect.Left -and $tile.X -lt $rect.Right -and $tile.Y -ge $rect.Top -and $tile.Y -lt $rect.Bottom) -and [TestNative]::GetForegroundWindow() -eq $foreground)
    $rect
}

function Start-Dock([string] $Labels, [string] $Suffix) {
    $script:config = Join-Path $work "config-$monitorIndex-$Suffix.json"
    @{
        log_level = 'debug'
        dock      = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom'; labels = $Labels }
        items     = @(
            @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
            @{ id = 2; label = 'A Rather Long Folder Name'; target = @{ kind = 'folder'; path = 'C:\Windows'; open_as = 'stack' } },
            @{ id = 3; label = 'Missing App'; target = @{ kind = 'executable'; path = 'C:\RustDock-missing\nothing.exe' } }
        )
    } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
    $script:log = Join-Path $work "rustdock-$monitorIndex-$Suffix.log"
    $script:rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
    Start-Sleep -Milliseconds 800
    $script:dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
    [bool]$verified
}

$Monitors = @($MonitorList -split ',' | ForEach-Object { [int]$_ })
$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$foreground = [TestNative]::GetForegroundWindow()

foreach ($monitorIndex in $Monitors) {
    $full = $monitorIndex -eq $Monitors[0]
    $monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${monitorIndex}: " }
    if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=(\d+) .* work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
        throw "monitor index $monitorIndex not found"
    }
    $monitorName = $Matches[1]
    $scale = [int]$Matches[2] / 96
    $workArea = [pscustomobject]@{ Left = [int]$Matches[5]; Top = [int]$Matches[6]; Right = [int]$Matches[5] + [int]$Matches[3]; Bottom = [int]$Matches[6] + [int]$Matches[4] }
    $monitorId = $Matches[7]
    [void]($monitorLine -match 'bounds=(\d+)x(\d+)@(-?\d+),(-?\d+)')
    $screenBottom = [int]$Matches[4] + [int]$Matches[2]
    Write-Host "== $monitorName at $([int]($scale * 100))%"
    $rustdock = $null
    try {
        Add-Check 'starts and verifies its placement' (Start-Dock 'hover' 'hover')
        Enter-Dock
        $first = Test-Hover 0 'Notepad' 'the first tile'
        $second = Test-Hover 1 'A Rather Long Folder Name' 'a long label'
        $missing = Test-Hover 2 'Missing App (target not found)' 'a missing target'
        if ($first -and $second) {
            $short = $first.Right - $first.Left
            $long = $second.Right - $second.Left
            Add-Check 'labels are sized to their text' ($long -gt $short * 2) "short=$short long=$long"
        }
        if ($first -and $missing) {
            $dockRect = Get-Rect $dock
            Save-Region ($dockRect.Left - 80) ($missing.Top - 10) ($dockRect.Right + 80) $dockRect.Bottom "labels-$monitorIndex"
        }
        Move-Away
        Add-Check 'the label hides when the pointer leaves the dock' ([bool](Wait-Until { -not (Get-ProcessWindow $LABEL_TITLE) } 2))

        if ($full) {
            Enter-Dock
            [void](Test-Hover 0 'Notepad' 'the first tile again')
            $tile = Get-TileCenter 0
            if ([TestNative]::RootWindowAt($tile.X, $tile.Y) -eq $dock) {
                [TestNative]::RightClick($tile.X, $tile.Y)
                $menu = Wait-Until { Get-ProcessWindow 'RustDock Menu' } 5
                Add-Check 'the label hides while a menu is open' ($menu -and [bool](Wait-Until { -not (Get-ProcessWindow $LABEL_TITLE) } 2))
                if ($menu -and [TestNative]::GetForegroundWindow() -eq $menu) {
                    [TestNative]::TypeKey($VK_ESCAPE)
                }
                $back = Wait-Until { -not (Get-ProcessWindow 'RustDock Menu') -and (Get-ProcessWindow $LABEL_TITLE) } 3
                Add-Check 'the label returns when the menu closes with the pointer still on the tile' ([bool]$back)
            }
            else {
                Add-Check 'dock is under the right-click point' $false 'click skipped'
            }
            Move-Away
            [void](Wait-Until { -not (Get-ProcessWindow $LABEL_TITLE) } 2)
            Start-Sleep -Seconds 1
            $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 10
            Add-Check 'idle CPU and wakeups stay at zero after hovering' ([bool]$idle.IdleOk) "cpu_ms=$($idle.CpuMs) wakeups=$($idle.OtherSwitchesPerSec) input_wakeups=$($idle.InputSwitchesPerSec) cursor_moved=$($idle.CursorMoved) gdi=$($idle.GdiObjects) user=$($idle.UserObjects) private_mb=$($idle.PrivateBytesMB)"
            $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
            Add-Check 'no warnings, errors or panics' ($problems.Count -eq 0) (($problems | Select-Object -First 3) -join ' | ')
            Stop-Process -Id $rustdock.Id -Force
            Start-Sleep -Milliseconds 500

            Add-Check 'starts with labels turned off' (Start-Dock 'never' 'never')
            Enter-Dock
            $tile = Get-TileCenter 0
            [TestNative]::MovePointer($tile.X, $tile.Y)
            Start-Sleep -Seconds 1
            Add-Check 'no label appears with labels: never' (-not (Get-ProcessWindow $LABEL_TITLE) -and (@(Select-String -Path $log -Pattern 'label shown').Count -eq 0))
            Move-Away
        }
    }
    catch {
        Add-Check 'label check' $false "$_"
    }
    finally {
        if ($null -ne $rustdock -and -not $rustdock.HasExited) {
            Stop-Process -Id $rustdock.Id -Force
        }
        [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
    }
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
