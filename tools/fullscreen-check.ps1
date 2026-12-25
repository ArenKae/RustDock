param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 2,
    [int] $Other = 0,
    [string[]] $Behaviors = @('raise_on_hover', 'auto_hide', 'always_on_top')
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\fullscreen-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdfullscreen.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
. (Join-Path $PSScriptRoot 'TestWindows.ps1')
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$GWL_EXSTYLE = -20
$WS_EX_TOPMOST = 0x8
$WM_CLOSE = 0x0010
$SETTLE_MS = 600

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Behavior, [string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Behavior = $Behavior; Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  [{0}] {1}: {2} {3}" -f $Behavior, $result, $Name, $Detail)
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

function Get-MonitorInfo([int] $Index) {
    $line = & $copy --list-monitors | Where-Object { $_ -match "^${Index}: " }
    if (-not ($line -match 'name="([^"]*)" primary=(\w+) dpi=(\d+) bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
        throw "monitor index $Index not found"
    }
    [pscustomobject]@{
        Name = $Matches[1]; Primary = $Matches[2] -eq 'true'; Dpi = [int]$Matches[3]
        Width = [int]$Matches[4]; Height = [int]$Matches[5]; Left = [int]$Matches[6]; Top = [int]$Matches[7]
        Right = [int]$Matches[6] + [int]$Matches[4]; Bottom = [int]$Matches[7] + [int]$Matches[5]
        Id = $Matches[12]
    }
}

function Get-Count($Run, [string] $Text) {
    @(Select-String -Path $Run.Log -SimpleMatch $Text).Count
}

function Test-TriggerArmed($Run) {
    $last = Select-String -Path $Run.Log -Pattern 'trigger (armed|disarmed)' | Select-Object -Last 1
    [bool]($last -and $last.Line -match 'trigger armed')
}

function Get-DockRect($Run) {
    $line = Select-String -Path $Run.Log -Pattern 'placement applied .* dock=(\d+)x(\d+)@(-?\d+),(-?\d+)' | Select-Object -Last 1
    if (-not $line) { return $null }
    $parts = $line.Matches[0].Groups
    [pscustomobject]@{ Left = [int]$parts[3].Value; Top = [int]$parts[4].Value; Width = [int]$parts[1].Value; Height = [int]$parts[2].Value }
}

function Get-DockCenter($Run) {
    $rect = Get-DockRect $Run
    [pscustomobject]@{ X = $rect.Left + [int]($rect.Width / 2); Y = $rect.Top + [int]($rect.Height / 2) }
}

function Test-Topmost([IntPtr] $Window) {
    ([TestNative]::GetWindowLong($Window, $GWL_EXSTYLE) -band $WS_EX_TOPMOST) -ne 0
}

function Start-Dock([string] $Name, [string] $Behavior, $Where, [object[]] $Items) {
    $config = Join-Path $work "$Name.json"
    $items = if ($Items) { $Items } else {
        foreach ($id in 1..3) {
            @{ id = $id; label = "Item $id"; target = @{ kind = 'executable'; path = '%SystemRoot%\notepad.exe' } }
        }
    }
    @{ dock = @{ monitor = @{ device_path = $Where.Id; name = $Where.Name }; edge = 'bottom'; behavior = $Behavior }; items = @($items) } |
        ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
    $log = Join-Path $work "$Name.log"
    $process = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $ready = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'fullscreen detection registered' -Quiet) } 15
    Start-Sleep -Milliseconds 700
    $run = [pscustomobject]@{ Process = $process; Log = $log; Ready = [bool]$ready; Dock = [TestNative]::FindProcessWindow([uint32]$process.Id, '', 'RustDock') }
    $run
}

function Stop-Dock($Run) {
    if ($null -ne $Run -and -not $Run.Process.HasExited) {
        Stop-Process -Id $Run.Process.Id -Force
    }
}

function Start-Probe($Where, [switch] $Player, [switch] $Windowed) {
    $probe = Start-FullscreenProbe -Left $Where.Left -Top $Where.Top -Width $Where.Width -Height $Where.Height -Player:$Player -Windowed:$Windowed
    if (-not (Wait-Until { [TestNative]::GetForegroundWindow() -eq $probe.Window } 0.5)) {
        $x = $Where.Left + [int]($Where.Width / 2)
        $y = $Where.Top + [int]($Where.Height / 2)
        if ([TestNative]::RootWindowAt($x, $y) -eq $probe.Window) {
            [TestNative]::Click($x, $y)
        }
    }
    $probe
}

function Test-Problems($Run, [string] $Behavior) {
    $problems = @(Select-String -Path $Run.Log, "$($Run.Log).err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
    Add-Check $Behavior 'no warnings, errors or panics' ($problems.Count -eq 0) (($problems | Select-Object -First 2) -join ' | ')
}

function Test-Behavior([string] $Behavior) {
    $run = $null
    $probe = $null
    $notepad = $null
    $maximized = $null
    try {
        $run = Start-Dock "behavior-$Behavior" $Behavior $target
        Add-Check $Behavior 'the dock starts with fullscreen detection registered' ($run.Ready -and $run.Dock -ne [IntPtr]::Zero)
        $armedExpected = $Behavior -ne 'always_on_top'
        Add-Check $Behavior "the trigger starts $(if ($armedExpected) { 'armed' } else { 'disarmed' })" ((Test-TriggerArmed $run) -eq $armedExpected)
        $center = Get-DockCenter $run
        $edgeX = $center.X
        $edgeY = $target.Bottom - 1

        $entered = Get-Count $run 'fullscreen=true'
        $probe = Start-Probe $target
        $seen = Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 4
        Add-Check $Behavior 'a fullscreen window on the dock''s monitor suppresses the dock' ([bool]$seen)
        Start-Sleep -Milliseconds $SETTLE_MS
        $hidden = -not [TestNative]::IsWindowVisible($run.Dock)
        $behind = [TestNative]::IsWindowVisible($run.Dock) -and -not (Test-Topmost $run.Dock) -and ([TestNative]::ZIndex($run.Dock) -gt [TestNative]::ZIndex($probe.Window))
        Add-Check $Behavior 'the dock is hidden or behind the fullscreen window' ($hidden -or $behind) "hidden=$hidden behind=$behind"
        Add-Check $Behavior 'the trigger is disarmed while suppressed' (-not (Test-TriggerArmed $run))
        Add-Check $Behavior 'the dock did not take the foreground' ([TestNative]::GetForegroundWindow() -eq $probe.Window)

        [TestNative]::MovePointer($edgeX, $edgeY)
        Start-Sleep -Milliseconds $SETTLE_MS
        Add-Check $Behavior 'the pointer at the edge does not bring the dock over the fullscreen window' ([TestNative]::RootWindowAt($center.X, $center.Y) -eq $probe.Window)
        [TestNative]::MovePointer($target.Left + [int]($target.Width / 2), $target.Top + [int]($target.Height / 2))

        $left = Get-Count $run 'fullscreen=false'
        Stop-FullscreenProbe $probe
        $probe = $null
        $gone = Wait-Until { (Get-Count $run 'fullscreen=false') -gt $left } 4
        Add-Check $Behavior 'closing the fullscreen window releases the dock' ([bool]$gone)
        Start-Sleep -Milliseconds $SETTLE_MS
        Add-Check $Behavior "the trigger is $(if ($armedExpected) { 'armed' } else { 'disarmed' }) again" ((Test-TriggerArmed $run) -eq $armedExpected)
        if ($Behavior -eq 'always_on_top') {
            Add-Check $Behavior 'the dock is back above windows' ([TestNative]::IsWindowVisible($run.Dock) -and (Test-Topmost $run.Dock))
        }
        else {
            [TestNative]::MovePointer($edgeX, $edgeY)
            $raised = Wait-Until { [TestNative]::IsWindowVisible($run.Dock) -and (Test-Topmost $run.Dock) } 3
            Add-Check $Behavior 'the pointer at the edge brings the dock up again' ([bool]$raised)
            [TestNative]::MovePointer($target.Left + [int]($target.Width / 2), $target.Top + [int]($target.Height / 3))
            $rested = Wait-Until { if ($Behavior -eq 'auto_hide') { -not [TestNative]::IsWindowVisible($run.Dock) } else { -not (Test-Topmost $run.Dock) } } 3
            Add-Check $Behavior 'the dock goes back to rest' ([bool]$rested)
        }

        Write-Host '  -- a window owned by the fullscreen one, like a player controller'
        $entered = Get-Count $run 'fullscreen=true'
        $probe = Start-Probe $target -Player
        [void](Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 4)
        $left = Get-Count $run 'fullscreen=false'
        [void][TestNative]::ShowWindow($probe.Controller, $SW_SHOWNA)
        Start-Sleep -Milliseconds 300
        $bar = [pscustomobject]@{ X = $edgeX; Y = $target.Bottom - 30 }
        if ([TestNative]::RootWindowAt($bar.X, $bar.Y) -eq $probe.Controller) {
            [TestNative]::Click($bar.X, $bar.Y)
            Start-Sleep -Milliseconds $SETTLE_MS
            Add-Check $Behavior 'the owned window takes the foreground' ([TestNative]::GetForegroundWindow() -eq $probe.Controller)
            [TestNative]::MovePointer($edgeX, $edgeY)
            Start-Sleep -Milliseconds $SETTLE_MS
            $kept = (Get-Count $run 'fullscreen=false') -eq $left -and -not (Test-TriggerArmed $run)
            Add-Check $Behavior 'the dock stays suppressed while an owned window has the foreground' ($kept -and [TestNative]::RootWindowAt($center.X, $center.Y) -ne $run.Dock)
            [void][TestNative]::ShowWindow($probe.Controller, 0)
            Start-Sleep -Milliseconds $SETTLE_MS
            $kept = (Get-Count $run 'fullscreen=false') -eq $left -and -not (Test-TriggerArmed $run)
            Add-Check $Behavior 'the dock stays suppressed after the owned window hides' ($kept -and [TestNative]::RootWindowAt($center.X, $center.Y) -ne $run.Dock)
        }
        else {
            Add-Check $Behavior 'the owned window is under the click point' $false 'click skipped'
        }
        foreach ($place in @{ Name = 'the same monitor'; Where = $target }, @{ Name = 'another monitor'; Where = $elsewhere }) {
            $corner = [pscustomobject]@{ X = $place.Where.Left + 200; Y = $place.Where.Top + 200 }
            [void][TestNative]::MoveTo($probe.Dialog, $corner.X, $corner.Y, 400, 250)
            [void][TestNative]::ShowWindow($probe.Dialog, $SW_SHOWNA)
            [void][TestNative]::RaiseWithoutActivating($probe.Dialog)
            $spot = [pscustomobject]@{ X = $corner.X + 200; Y = $corner.Y + 150 }
            if (Wait-Until { [TestNative]::RootWindowAt($spot.X, $spot.Y) -eq $probe.Dialog } 2) {
                [TestNative]::Click($spot.X, $spot.Y)
                Start-Sleep -Milliseconds $SETTLE_MS
                Add-Check $Behavior "an unowned dialog of the fullscreen app on $($place.Name) takes the foreground" ([TestNative]::GetForegroundWindow() -eq $probe.Dialog)
                [TestNative]::MovePointer($edgeX, $edgeY)
                Start-Sleep -Milliseconds $SETTLE_MS
                $kept = (Get-Count $run 'fullscreen=false') -eq $left -and -not (Test-TriggerArmed $run)
                Add-Check $Behavior "the dock stays suppressed with that dialog on $($place.Name)" ($kept -and [TestNative]::RootWindowAt($center.X, $center.Y) -ne $run.Dock)
            }
            else {
                $over = [TestNative]::RootWindowAt($spot.X, $spot.Y)
                Add-Check $Behavior "the dialog on $($place.Name) is under the click point" $false "click skipped, found $([TestNative]::ClassOf($over)) '$([TestNative]::TitleOf($over))'"
            }
        }
        [void][TestNative]::ShowWindow($probe.Dialog, 0)
        [TestNative]::MovePointer($target.Left + [int]($target.Width / 2), $target.Top + [int]($target.Height / 2))
        Stop-FullscreenProbe $probe
        $probe = $null
        [void](Wait-Until { (Get-Count $run 'fullscreen=false') -gt $left } 4)
        Start-Sleep -Milliseconds $SETTLE_MS

        Write-Host '  -- the foreground window becomes fullscreen without an activation'
        $probe = Start-Probe $target -Windowed
        Start-Sleep -Milliseconds 1000
        Add-Check $Behavior 'the window has the foreground before it becomes fullscreen' ([TestNative]::GetForegroundWindow() -eq $probe.Window)
        foreach ($from in 'window', 'maximized') {
            Set-ProbeMode $probe $from
            Start-Sleep -Milliseconds 1000
            $entered = Get-Count $run 'fullscreen=true'
            $left = Get-Count $run 'fullscreen=false'
            Set-ProbeMode $probe 'fullscreen'
            $seen = Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 2
            Add-Check $Behavior "going from $from to fullscreen suppresses the dock" ([bool]$seen -and -not (Test-TriggerArmed $run))
            [TestNative]::MovePointer($edgeX, $edgeY)
            Start-Sleep -Milliseconds $SETTLE_MS
            Add-Check $Behavior "the pointer at the edge does not bring the dock over it (from $from)" ([TestNative]::RootWindowAt($center.X, $center.Y) -eq $probe.Window)
            [TestNative]::MovePointer($target.Left + [int]($target.Width / 2), $target.Top + [int]($target.Height / 2))
            Set-ProbeMode $probe $from
            $gone = Wait-Until { (Get-Count $run 'fullscreen=false') -gt $left } 2
            Add-Check $Behavior "going back from fullscreen to $from releases the dock" ([bool]$gone -and (Test-TriggerArmed $run) -eq $armedExpected)
        }
        Add-Check $Behavior 'the window kept the foreground all along' ([TestNative]::GetForegroundWindow() -eq $probe.Window)
        Stop-FullscreenProbe $probe
        $probe = $null
        Start-Sleep -Milliseconds $SETTLE_MS

        Write-Host '  -- activation moves'
        $entered = Get-Count $run 'fullscreen=true'
        $left = Get-Count $run 'fullscreen=false'
        $probe = Start-Probe $target
        [void](Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 4)
        $notepad = Start-HiddenNotepad -Left ($target.Left + 100) -Top ($target.Top + 100) -Width 600 -Height 400
        Start-Sleep -Milliseconds 500
        $click = [pscustomobject]@{ X = $target.Left + 300; Y = $target.Top + 300 }
        if ([TestNative]::RootWindowAt($click.X, $click.Y) -eq $notepad.Window) {
            [TestNative]::Click($click.X, $click.Y)
            $released = Wait-Until { (Get-Count $run 'fullscreen=false') -gt $left } 4
            Add-Check $Behavior 'activating a normal window on top of the fullscreen one releases the dock' ([bool]$released)
            $entered = Get-Count $run 'fullscreen=true'
            $back = [pscustomobject]@{ X = $target.Right - 20; Y = $target.Top + 200 }
            if ([TestNative]::RootWindowAt($back.X, $back.Y) -eq $probe.Window) {
                [TestNative]::Click($back.X, $back.Y)
                $again = Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 4
                Add-Check $Behavior 'activating the fullscreen window again suppresses the dock again' ([bool]$again)
            }
            else {
                Add-Check $Behavior 'the fullscreen window is under the click point' $false 'click skipped'
            }
        }
        else {
            Add-Check $Behavior 'Notepad is under the click point' $false 'click skipped'
        }
        Stop-FullscreenProbe $probe
        $probe = $null
        if ($notepad) {
            [void][TestNative]::PostMessageW($notepad.Window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 400
            if (-not $notepad.Process.HasExited) { Stop-Process -Id $notepad.Process.Id -Force }
            $notepad = $null
        }
        Start-Sleep -Milliseconds $SETTLE_MS

        $entered = Get-Count $run 'fullscreen=true'
        $maximized = Start-HiddenNotepad -Left ($target.Left + 100) -Top ($target.Top + 100) -Maximize
        Start-Sleep -Milliseconds 600
        $middle = [pscustomobject]@{ X = $target.Left + [int]($target.Width / 2); Y = $target.Top + [int]($target.Height / 2) }
        if ([TestNative]::RootWindowAt($middle.X, $middle.Y) -eq $maximized.Window) {
            [TestNative]::Click($middle.X, $middle.Y)
            Start-Sleep -Milliseconds 1200
            Add-Check $Behavior 'a maximized ordinary window does not suppress the dock' ((Get-Count $run 'fullscreen=true') -eq $entered)
        }
        else {
            Add-Check $Behavior 'the maximized Notepad is under the click point' $false 'click skipped'
        }
        Stop-Process -Id $maximized.Process.Id -Force
        $maximized = $null

        Add-Check $Behavior 'the dock is still running' (-not $run.Process.HasExited)
        Add-Check $Behavior 'placement never diverged' ((Get-Count $run 'placement did not converge') -eq 0)
        Test-Problems $run $Behavior
    }
    catch {
        Add-Check $Behavior 'scenario' $false "$_"
    }
    finally {
        Stop-FullscreenProbe $probe
        foreach ($leftover in $notepad, $maximized) {
            if ($leftover -and -not $leftover.Process.HasExited) { Stop-Process -Id $leftover.Process.Id -Force }
        }
        Stop-Dock $run
    }
}

function Test-Menu {
    $run = $null
    $probe = $null
    try {
        $run = Start-Dock 'menu' 'raise_on_hover' $target
        $center = Get-DockCenter $run
        $rect = Get-DockRect $run
        $point = [pscustomobject]@{ X = $rect.Left + 3; Y = $center.Y }
        [TestNative]::MovePointer($point.X, $target.Bottom - 1)
        [void](Wait-Until { [TestNative]::RootWindowAt($point.X, $point.Y) -eq $run.Dock } 3)
        if ([TestNative]::RootWindowAt($point.X, $point.Y) -ne $run.Dock) {
            Add-Check 'menu' 'the dock is under the right-click point' $false 'click skipped'
            return
        }
        [TestNative]::RightClick($point.X, $point.Y)
        $menu = Wait-Until { $window = [TestNative]::FindProcessWindow([uint32]$run.Process.Id, '', 'RustDock Menu'); if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } } 4
        Add-Check 'menu' 'the context menu opens' ([bool]$menu)
        if (-not $menu) { return }
        $probe = Start-Probe $target
        $closed = Wait-Until { -not [TestNative]::IsWindowVisible($menu) } 4
        Add-Check 'menu' 'a fullscreen window closes an open menu' ([bool]$closed)
        $lowered = Wait-Until { [TestNative]::RootWindowAt($center.X, $center.Y) -eq $probe.Window } 0.6
        Add-Check 'menu' 'the dock is not left raised over the fullscreen window' ([bool]$lowered)
        Test-Problems $run 'menu'
    }
    catch {
        Add-Check 'menu' 'scenario' $false "$_"
    }
    finally {
        Stop-FullscreenProbe $probe
        Stop-Dock $run
    }
}

function Test-StartMenuForeground {
    $processId = [TestNative]::ProcessOf([TestNative]::GetForegroundWindow())
    $name = try { (Get-Process -Id $processId -ErrorAction Stop).ProcessName } catch { '' }
    $name -in @('StartMenuExperienceHost', 'SearchApp', 'SearchUI', 'ShellExperienceHost')
}

function Test-StartMenu([ValidateSet('menu', 'stack')] [string] $Case) {
    $name = "start menu $Case"
    $run = $null
    $probe = $null
    try {
        $items = @(
            @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\notepad.exe' } },
            @{ id = 2; label = 'Web'; target = @{ kind = 'folder'; path = '%SystemRoot%\Web'; open_as = 'stack' } }
        )
        $run = Start-Dock "start-menu-$Case" 'raise_on_hover' $target $items
        $center = Get-DockCenter $run
        $rect = Get-DockRect $run
        $point = [pscustomobject]@{ X = $rect.Left + [int]($rect.Width * $(if ($Case -eq 'menu') { 0.3 } else { 0.7 })); Y = $center.Y }
        $entered = Get-Count $run 'fullscreen=true'
        $probe = Start-Probe $target
        $suppressed = Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 2
        if (-not $suppressed) {
            $inside = [pscustomobject]@{ X = $target.Left + [int]($target.Width / 2); Y = $target.Top + [int]($target.Height / 3) }
            if ([TestNative]::RootWindowAt($inside.X, $inside.Y) -eq $probe.Window) {
                [TestNative]::Click($inside.X, $inside.Y)
                $suppressed = Wait-Until { (Get-Count $run 'fullscreen=true') -gt $entered } 2
            }
        }
        $foreground = [TestNative]::GetForegroundWindow()
        Add-Check $name 'the fullscreen window suppresses the dock first' ([bool]$suppressed) "foreground=$([TestNative]::ClassOf($foreground)) '$([TestNative]::TitleOf($foreground))'"
        Start-Sleep -Milliseconds $SETTLE_MS

        $left = Get-Count $run 'fullscreen=false'
        [TestNative]::TypeKey(0x5B)
        $opened = Wait-Until { Test-StartMenuForeground } 3
        Add-Check $name 'the Windows key opens the Start menu' ([bool]$opened)
        if (-not $opened) { return }
        $released = Wait-Until { (Get-Count $run 'fullscreen=false') -gt $left } 3
        Add-Check $name 'the Start menu releases the dock' ([bool]$released)
        Start-Sleep -Milliseconds $SETTLE_MS

        [TestNative]::MovePointer($point.X, $target.Bottom - 1)
        [void](Wait-Until { [TestNative]::RootWindowAt($point.X, $point.Y) -eq $run.Dock } 3)
        [TestNative]::MovePointer($point.X, $point.Y)
        Start-Sleep -Milliseconds 300
        if ([TestNative]::RootWindowAt($point.X, $point.Y) -ne $run.Dock) {
            Add-Check $name 'the dock is under the click point' $false 'click skipped'
            return
        }
        if ($Case -eq 'menu') { [TestNative]::RightClick($point.X, $point.Y) } else { [TestNative]::Click($point.X, $point.Y) }
        $title = if ($Case -eq 'menu') { 'RustDock Menu' } else { 'RustDock Stack' }
        $popup = Wait-Until { $window = [TestNative]::FindProcessWindow([uint32]$run.Process.Id, '', $title); if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } } 4
        Add-Check $name "the $Case opens over the Start menu" ([bool]$popup)
        if (-not $popup) { return }
        Start-Sleep -Milliseconds 2500
        Add-Check $name "the $Case is still open 2.5 s later" ([TestNative]::IsWindowVisible($popup))
        Add-Check $name 'the dock is still raised' (Test-Topmost $run.Dock)
        Add-Check $name "the $Case takes the foreground and the Start menu closes" ([TestNative]::GetForegroundWindow() -eq $popup -and -not (Test-StartMenuForeground)) "foreground=$([TestNative]::ClassOf([TestNative]::GetForegroundWindow()))"

        $outside = [pscustomobject]@{ X = $target.Right - 60; Y = $target.Top + 60 }
        if ($Case -eq 'stack' -and [TestNative]::RootWindowAt($outside.X, $outside.Y) -eq $probe.Window) {
            $how = 'a click on the fullscreen window'
            [TestNative]::Click($outside.X, $outside.Y)
        }
        else {
            $how = 'Esc'
            [TestNative]::TypeKey(0x1B)
        }
        $closed = Wait-Until { -not [TestNative]::IsWindowVisible($popup) } 3
        Add-Check $name "$how closes the Start menu and the $Case" ([bool]$closed -and -not (Test-StartMenuForeground))
        Start-Sleep -Milliseconds $SETTLE_MS
        Add-Check $name 'the dock is suppressed again behind the fullscreen window' ([TestNative]::RootWindowAt($center.X, $center.Y) -eq $probe.Window -and -not (Test-TriggerArmed $run))
        Test-Problems $run $name
    }
    catch {
        Add-Check $name 'scenario' $false "$_"
    }
    finally {
        if (Test-StartMenuForeground) { [TestNative]::TypeKey(0x1B) }
        Stop-FullscreenProbe $probe
        Stop-Dock $run
    }
}

function Test-OtherMonitor {
    $run = $null
    $probe = $null
    try {
        $run = Start-Dock 'other-monitor' 'raise_on_hover' $elsewhere
        $entered = Get-Count $run 'fullscreen=true'
        $probe = Start-Probe $target
        Start-Sleep -Milliseconds 2000
        Add-Check 'other monitor' 'a fullscreen window on another monitor does not suppress the dock' ((Get-Count $run 'fullscreen=true') -eq $entered -and (Test-TriggerArmed $run)) "dock_on=$($elsewhere.Name) fullscreen_on=$($target.Name)"
        Stop-FullscreenProbe $probe
        $probe = $null
        Start-Sleep -Milliseconds 1200
        Add-Check 'other monitor' 'closing it changes nothing for that dock' ((Get-Count $run 'fullscreen=false') -eq 0 -and (Test-TriggerArmed $run))
        Test-Problems $run 'other monitor'
    }
    catch {
        Add-Check 'other monitor' 'scenario' $false "$_"
    }
    finally {
        Stop-FullscreenProbe $probe
        Stop-Dock $run
    }
}

$target = Get-MonitorInfo $Monitor
$elsewhere = Get-MonitorInfo $Other
Write-Host "== dock monitor $($target.Name) at $([int]($target.Dpi / 96 * 100))%, other monitor $($elsewhere.Name)"

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
try {
    foreach ($behavior in $Behaviors) {
        Write-Host "== $behavior"
        Test-Behavior $behavior
    }
    Write-Host '== context menu'
    Test-Menu
    foreach ($case in 'menu', 'stack') {
        Write-Host "== Start menu, $case"
        Test-StartMenu $case
    }
    Write-Host '== another monitor'
    Test-OtherMonitor
}
finally {
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
