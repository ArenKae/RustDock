param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [int] $Monitor = 0,
    [string[]] $Behaviors = @('raise_on_hover', 'auto_hide', 'always_on_top'),
    [int] $Crossings = 50,
    [int] $FastCrossings = 100,
    [int] $IdleSeconds = 20
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$measureScript = Join-Path $PSScriptRoot 'measure.ps1'
$work = Join-Path $repoRoot 'target\hover-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
if (-not ('StateWatch' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'StateWatch.cs')
}
. (Join-Path $PSScriptRoot 'TestWindows.ps1')
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$GWL_EXSTYLE = -20
$WS_EX_TOPMOST = 0x8
$WS_EX_TOOLWINDOW = 0x80
$WS_EX_APPWINDOW = 0x40000
$WS_EX_NOACTIVATE = 0x08000000
$WM_GETTEXTLENGTH = 0x000E
$VK_X = 0x58
$SETTLE_RAISE_MS = 300
$SETTLE_LOWER_MS = 450

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Behavior, [string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Behavior = $Behavior; Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  [{0}] {1}: {2} {3}" -f $Behavior, $result, $Name, $Detail)
}

function Wait-Until([scriptblock] $Condition, [int] $TimeoutSeconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        if (& $Condition) {
            return $true
        }
        Start-Sleep -Milliseconds 150
    }
    $false
}

function Get-LogCount([string] $Log, [string] $Text) {
    @(Select-String -Path $Log -SimpleMatch $Text).Count
}

function Get-Center([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    [pscustomobject]@{ X = [int](($rect.Left + $rect.Right) / 2); Y = [int](($rect.Top + $rect.Bottom) / 2) }
}

function Test-Topmost([IntPtr] $Window) {
    ([TestNative]::GetWindowLong($Window, $GWL_EXSTYLE) -band $WS_EX_TOPMOST) -ne 0
}

function Test-Raised($Dock, $Editor) {
    [TestNative]::IsWindowVisible($Dock) -and (Test-Topmost $Dock) -and
    ([TestNative]::ZIndex($Dock) -lt [TestNative]::ZIndex($Editor))
}

function Test-AtRest([string] $Behavior, $Dock, $Editor) {
    switch ($Behavior) {
        'raise_on_hover' {
            [TestNative]::IsWindowVisible($Dock) -and -not (Test-Topmost $Dock) -and
            ([TestNative]::ZIndex($Dock) -gt [TestNative]::ZIndex($Editor))
        }
        'auto_hide' { -not [TestNative]::IsWindowVisible($Dock) }
        'always_on_top' { Test-Raised $Dock $Editor }
    }
}

$monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" .* work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$area = [pscustomobject]@{ Left = [int]$Matches[4]; Top = [int]$Matches[5]; Width = [int]$Matches[2]; Height = [int]$Matches[3] }
$monitorId = $Matches[6]
$editorCenter = [pscustomobject]@{ X = $area.Left + [int]($area.Width / 2); Y = $area.Top + [int]($area.Height / 2) }

function Invoke-Behavior([string] $Behavior) {
    $notepad = $null
    $rustdock = $null
    try {
        $started = Start-HiddenNotepad -Left ($area.Left + 100) -Top ($area.Top + 100) -Maximize
        $notepad = $started.Process
        $editor = $started.Window
        Start-Sleep -Milliseconds 600
        if ([TestNative]::RootWindowAt($editorCenter.X, $editorCenter.Y) -ne $editor) {
            Add-Check $Behavior 'Notepad is the window under the click point' $false 'aborted before clicking'
            return
        }
        [TestNative]::Click($editorCenter.X, $editorCenter.Y)
        if (-not (Wait-Until { [TestNative]::GetForegroundWindow() -eq $editor } 3)) {
            Add-Check $Behavior 'Notepad became the foreground window' $false 'aborted before typing'
            return
        }
        $edit = [TestNative]::FindChild($editor, 'Edit')

        $items = foreach ($id in 1..6) {
            @{ id = $id; label = "Item $id"; target = @{ kind = 'executable'; path = '%SystemRoot%\notepad.exe' } }
        }
        $config = Join-Path $work "$Behavior.json"
        @{ dock = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom'; behavior = $Behavior }; items = @($items) } |
            ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
        $log = Join-Path $work "$Behavior.log"
        $rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
            -RedirectStandardOutput $log -RedirectStandardError "$log.err"
        $readyText = if ($Behavior -eq 'auto_hide') { 'visibility started' } else { 'placement verified' }
        $started = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch $readyText -Quiet) } 15
        Start-Sleep -Milliseconds 300
        $id = [uint32]$rustdock.Id
        $dock = [TestNative]::FindProcessWindow($id, '', 'RustDock')

        Add-Check $Behavior 'startup keeps Notepad in the foreground' ($started -and [TestNative]::GetForegroundWindow() -eq $editor)
        $before = & $measureScript -ProcessId $rustdock.Id -Seconds 0
        Add-Check $Behavior 'dock starts at rest' (Test-AtRest $Behavior $dock $editor)
        $exStyleAtStart = [TestNative]::GetWindowLong($dock, $GWL_EXSTYLE) -band (-bnot $WS_EX_TOPMOST)
        Add-Check $Behavior 'the dock has no Alt+Tab or taskbar entry' ((($exStyleAtStart -band $WS_EX_TOOLWINDOW) -ne 0) -and (($exStyleAtStart -band $WS_EX_APPWINDOW) -eq 0) -and (($exStyleAtStart -band $WS_EX_NOACTIVATE) -ne 0)) ('ex_style=0x{0:X}' -f $exStyleAtStart)
        $lastTrigger = Select-String -Path $log -Pattern 'trigger (armed|disarmed)' | Select-Object -Last 1
        $triggerArmed = [bool]($lastTrigger -and $lastTrigger.Line -match 'trigger armed region=(\d+)x(\d+)@(-?\d+),(-?\d+)')
        $triggerExpected = $Behavior -ne 'always_on_top'
        Add-Check $Behavior "trigger is $(if ($triggerExpected) { 'armed' } else { 'disarmed' })" ($triggerArmed -eq $triggerExpected)

        if ($triggerExpected) {
            $hover = [pscustomobject]@{ X = [int]$Matches[3] + [int]([int]$Matches[1] / 2); Y = [int]$Matches[4] + [int]([int]$Matches[2] / 2) }
            $under = [TestNative]::RootWindowAt($hover.X, $hover.Y)
            Add-Check $Behavior 'the trigger region leaves the window under it clickable' ([TestNative]::ProcessOf($under) -ne $id) "under='$([TestNative]::ClassOf($under))'"
        }
        else {
            $hover = Get-Center $dock
        }
        $rounds = if ($triggerExpected) { $Crossings } else { 10 }
        $raised = 0
        $rested = 0
        $kept = 0
        $typed = 0
        for ($round = 1; $round -le $rounds; $round++) {
            [TestNative]::MovePointer($hover.X, $hover.Y)
            Start-Sleep -Milliseconds $SETTLE_RAISE_MS
            if (Test-Raised $dock $editor) {
                $raised++
            }
            if ([TestNative]::GetForegroundWindow() -ne $editor) {
                break
            }
            [TestNative]::TypeKey($VK_X)
            $typed++
            [TestNative]::MovePointer($editorCenter.X, $editorCenter.Y)
            Start-Sleep -Milliseconds $SETTLE_LOWER_MS
            if (Test-AtRest $Behavior $dock $editor) {
                $rested++
            }
            if ([TestNative]::GetForegroundWindow() -eq $editor) {
                $kept++
            }
        }
        Start-Sleep -Milliseconds 200
        $length = [int][TestNative]::SendMessageW($edit, $WM_GETTEXTLENGTH, [IntPtr]::Zero, [IntPtr]::Zero)
        Add-Check $Behavior "raised above maximized Notepad on hover ($rounds rounds)" ($raised -eq $rounds) "raised=$raised"
        Add-Check $Behavior 'back at rest after leaving' ($rested -eq $rounds) "rested=$rested"
        Add-Check $Behavior 'Notepad kept the foreground every round' ($kept -eq $rounds) "kept=$kept"
        Add-Check $Behavior 'every keystroke reached Notepad' (($typed -eq $rounds) -and ($length -eq $typed)) "typed=$typed notepad_length=$length"

        for ($round = 1; $round -le $FastCrossings; $round++) {
            [TestNative]::MovePointer($hover.X, $hover.Y)
            Start-Sleep -Milliseconds 40
            [TestNative]::MovePointer($editorCenter.X, $editorCenter.Y)
            Start-Sleep -Milliseconds 40
        }
        Start-Sleep -Milliseconds 1000
        Add-Check $Behavior "at rest after $FastCrossings fast crossings" (Test-AtRest $Behavior $dock $editor)
        Add-Check $Behavior 'Notepad still in the foreground' ([TestNative]::GetForegroundWindow() -eq $editor)

        $traces = foreach ($round in 1..5) {
            $watch = [StateWatch]::new($dock)
            Start-Sleep -Milliseconds 150
            [TestNative]::MovePointer($hover.X, $hover.Y)
            Start-Sleep -Milliseconds 700
            [TestNative]::MovePointer($editorCenter.X, $editorCenter.Y)
            Start-Sleep -Milliseconds 1000
            ($watch.Stop()) -join ','
        }
        $clean = switch ($Behavior) {
            'raise_on_hover' { '^Vn,VT,Vn$' }
            'auto_hide' { '^Hn(,Vn)?,VT(,Vn)?,Hn$' }
            'always_on_top' { '^VT$' }
        }
        $flickers = @($traces | Where-Object { $_ -notmatch $clean })
        Add-Check $Behavior 'every raise and lower is one clean transition, with no visibility or z-order flicker (5 rounds sampled as fast as possible)' ($flickers.Count -eq 0) (($traces | Group-Object | ForEach-Object { "$($_.Name) x$($_.Count)" }) -join ' | ')
        $exStyleAtEnd = [TestNative]::GetWindowLong($dock, $GWL_EXSTYLE) -band (-bnot $WS_EX_TOPMOST)
        Add-Check $Behavior 'the window styles are unchanged after every raise and lower' ($exStyleAtEnd -eq $exStyleAtStart) ('ex_style=0x{0:X}->0x{1:X}' -f $exStyleAtStart, $exStyleAtEnd)

        $sample =& $measureScript -ProcessId $rustdock.Id -Seconds $IdleSeconds
        Add-Check $Behavior "idle afterwards ($IdleSeconds s)" ([bool]$sample.IdleOk) "cpu_ms=$($sample.CpuMs) wakeups_per_s=$($sample.OtherSwitchesPerSec) input_wakeups=$($sample.InputSwitchesPerSec) cursor_moved=$($sample.CursorMoved) private_mb=$($sample.PrivateBytesMB)"
        Add-Check $Behavior 'no handle, GDI, USER or memory growth across the crossings' ($sample.Handles -le $before.Handles + 4 -and $sample.GdiObjects -le $before.GdiObjects + 2 -and $sample.UserObjects -le $before.UserObjects + 2 -and $sample.PrivateBytesMB -le $before.PrivateBytesMB + 3) "handles=$($before.Handles)->$($sample.Handles) gdi=$($before.GdiObjects)->$($sample.GdiObjects) user=$($before.UserObjects)->$($sample.UserObjects) private_mb=$($before.PrivateBytesMB)->$($sample.PrivateBytesMB) threads=$($before.Threads)->$($sample.Threads)"
        Add-Check $Behavior 'no foreground change logged by the dock' ((Get-LogCount $log 'foreground window changed') -eq 0)
        Add-Check $Behavior 'placement never diverged' ((Get-LogCount $log 'placement did not converge') -eq 0)
        $raises = Get-LogCount $log 'dock raised'
        $lowers = (Get-LogCount $log 'dock lowered') + (Get-LogCount $log 'dock hidden')
        Write-Host "    log: raised=$raises lowered_or_hidden=$lowers"
    }
    catch {
        Add-Check $Behavior 'scenario' $false "$_"
    }
    finally {
        if ($null -ne $rustdock -and -not $rustdock.HasExited) {
            Stop-Process -Id $rustdock.Id -Force
        }
        if ($null -ne $notepad -and -not $notepad.HasExited) {
            Stop-Process -Id $notepad.Id -Force
        }
    }
}

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
try {
    foreach ($behavior in $Behaviors) {
        Write-Host "== $behavior on $monitorName"
        Invoke-Behavior $behavior
    }
}
finally {
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
