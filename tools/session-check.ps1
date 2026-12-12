param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\session-check'

$TASK_TRIGGER_LOGON = 9
$TASK_ACTION_EXEC = 0
$TASK_LOGON_INTERACTIVE_TOKEN = 3
$TASK_RUNLEVEL_LUA = 0
$TASK_CREATE_OR_UPDATE = 6
$TASK_ENUM_HIDDEN = 1
$TASK_STATE_READY = 3
$TASK_STATE_RUNNING = 4
$REAL_TASK = 'RustDock'
$scheduler = New-Object -ComObject Schedule.Service
$scheduler.Connect()
$taskRoot = $scheduler.GetFolder('\')
$currentUser = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$testNames = [System.Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)

function Get-TestTasks {
    foreach ($task in @($taskRoot.GetTasks($TASK_ENUM_HIDDEN))) {
        if ($task.Name -notlike 'RustDock.*') { continue }
        $actions = $task.Definition.Actions
        $action = if ($actions.Count -ge 1) { $actions.Item(1) }
        $path = if ($action -and $action.Type -eq $TASK_ACTION_EXEC) { [string]$action.Path } else { '' }
        $arguments = if ($action -and $action.Type -eq $TASK_ACTION_EXEC) { [string]$action.Arguments } else { '' }
        if ("$path $arguments".IndexOf($work, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            [void]$testNames.Add($task.Name)
            [pscustomobject]@{ Name = $task.Name; Path = $path; Arguments = $arguments; Enabled = [bool]$task.Enabled; Task = $task }
        }
    }
}

function Get-TaskXml([string] $Name) {
    try { $taskRoot.GetTask($Name).Xml } catch { $null }
}

function Get-TaskState([string] $Name) {
    try { $taskRoot.GetTask($Name).State } catch { $null }
}

function Remove-TestTasks {
    foreach ($entry in @(Get-TestTasks)) {
        try { $taskRoot.DeleteTask($entry.Name, 0) } catch { }
    }
    foreach ($name in $testNames) {
        if ($name -ne $REAL_TASK) {
            try { $taskRoot.DeleteTask($name, 0) } catch { }
        }
    }
}

function Register-OutsideTask([string] $Name, [string] $Path, [string] $Arguments) {
    $definition = $scheduler.NewTask(0)
    $definition.Principal.UserId = $currentUser
    $definition.Principal.LogonType = $TASK_LOGON_INTERACTIVE_TOKEN
    $trigger = $definition.Triggers.Create($TASK_TRIGGER_LOGON)
    $trigger.UserId = $currentUser
    $action = $definition.Actions.Create($TASK_ACTION_EXEC)
    $action.Path = $Path
    $action.Arguments = $Arguments
    [void]$taskRoot.RegisterTaskDefinition($Name, $definition, $TASK_CREATE_OR_UPDATE, $null, $null, $TASK_LOGON_INTERACTIVE_TOKEN)
}

function Get-TaskProblems($Entry) {
    $definition = $Entry.Task.Definition
    $problems = [System.Collections.Generic.List[string]]::new()
    $triggers = $definition.Triggers
    if ($triggers.Count -ne 1) {
        $problems.Add("triggers=$($triggers.Count)")
    }
    else {
        $trigger = $triggers.Item(1)
        if ($trigger.Type -ne $TASK_TRIGGER_LOGON) { $problems.Add("trigger_type=$($trigger.Type)") }
        if ([string]$trigger.UserId -ine $currentUser) { $problems.Add("trigger_user='$($trigger.UserId)'") }
        if ($trigger.Delay) { $problems.Add("delay=$($trigger.Delay)") }
        if (-not $trigger.Enabled) { $problems.Add('trigger_disabled') }
    }
    if ($definition.Actions.Count -ne 1) { $problems.Add("actions=$($definition.Actions.Count)") }
    $principal = $definition.Principal
    if ($principal.LogonType -ne $TASK_LOGON_INTERACTIVE_TOKEN) { $problems.Add("logon_type=$($principal.LogonType)") }
    if ($principal.RunLevel -ne $TASK_RUNLEVEL_LUA) { $problems.Add("run_level=$($principal.RunLevel)") }
    $settings = $definition.Settings
    if ($settings.Priority -ne 4) { $problems.Add("priority=$($settings.Priority)") }
    if ($settings.ExecutionTimeLimit -ne 'PT0S') { $problems.Add("time_limit=$($settings.ExecutionTimeLimit)") }
    if ($settings.DisallowStartIfOnBatteries) { $problems.Add('no_start_on_battery') }
    if ($settings.StopIfGoingOnBatteries) { $problems.Add('stops_on_battery') }
    if (-not $settings.Enabled) { $problems.Add('disabled') }
    $problems -join ' '
}

Remove-TestTasks
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_CLOSE = 0x0010
$WM_QUERYENDSESSION = 0x0011
$WM_ENDSESSION = 0x0016
$ENDSESSION_LOGOFF = 0x80000000
$VK_ESCAPE = 0x1B
$VK_CONTROL = 0x11
$VK_A = 0x41
$VK_NUMPAD0 = 0x60
$GWL_EXSTYLE = -20
$WS_EX_TOPMOST = 0x8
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

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Get-Subsystem([string] $Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $header = [BitConverter]::ToInt32($bytes, 0x3C)
    [BitConverter]::ToUInt16($bytes, $header + 24 + 68)
}

function Get-FileLog([string] $Name = 'rustdock.log') {
    $path = Join-Path $work "logs\$Name"
    if (Test-Path $path) { Get-Content -LiteralPath $path -Raw } else { '' }
}

function Get-ProcessWindow([int] $ProcessId, [string] $Title) {
    $window = [TestNative]::FindProcessWindow([uint32]$ProcessId, '', $Title)
    if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } else { $null }
}

function Find-Element($Root, [string] $Name, [string] $Type = '', [double] $TimeoutSeconds = 5) {
    $byName = [System.Windows.Automation.PropertyCondition]::new($Uia::NameProperty, $Name)
    if ($Type) {
        $controlType = [System.Windows.Automation.ControlType]::$Type
        $byName = [System.Windows.Automation.AndCondition]::new($byName,
            [System.Windows.Automation.PropertyCondition]::new($Uia::ControlTypeProperty, $controlType))
    }
    Wait-Until { $Root.FindFirst($Scope::Descendants, $byName) } $TimeoutSeconds
}

function Find-TextContaining($Root, [string] $Fragment) {
    $isText = [System.Windows.Automation.PropertyCondition]::new($Uia::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    foreach ($element in $Root.FindAll($Scope::Descendants, $isText)) {
        if ($element.Current.Name -like "*$Fragment*") { return $element.Current.Name }
    }
    $null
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

function Get-ToggleState($Element) {
    $toggle = Get-Pattern $Element ([System.Windows.Automation.TogglePattern]::Pattern)
    if (-not $toggle) { return $null }
    $toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On
}

function Move-PointerAway {
    [TestNative]::MovePointer($workArea.Left + [int]($workArea.Width / 2), $workArea.Top + [int]($workArea.Height / 3))
}

function Open-BackgroundMenu($Run) {
    $dock = [TestNative]::FindProcessWindow([uint32]$Run.Id, '', 'RustDock')
    $rect = Get-Rect $dock
    $point = [pscustomobject]@{ X = $rect.Left + 3; Y = [int](($rect.Top + $rect.Bottom) / 2) }
    [TestNative]::MovePointer($point.X, $screenBounds.Bottom - 1)
    [void](Wait-Until { [TestNative]::RootWindowAt($point.X, $point.Y) -eq $dock } 2)
    $under = [TestNative]::RootWindowAt($point.X, $point.Y)
    if ($under -ne $dock) {
        Add-Check 'the dock is under the right-click point' $false ("click skipped; found '{0}' class={1}" -f [TestNative]::TitleOf($under), [TestNative]::ClassOf($under))
        return $null
    }
    [TestNative]::RightClick($point.X, $point.Y)
    Wait-Until { Get-ProcessWindow $Run.Id 'RustDock Menu' } 5
}

function Invoke-MenuEntry([IntPtr] $Menu, [string] $Entry) {
    Invoke-Element (Find-Element ($Uia::FromHandle($Menu)) $Entry 'Button') $Menu "menu entry '$Entry'"
}

function Show-Settings($Run) {
    $menu = Open-BackgroundMenu $Run
    if (-not $menu) { return $null }
    Move-PointerAway
    [void](Invoke-MenuEntry $menu 'Dock settings…')
    $window = Wait-Until { Get-ProcessWindow $Run.Id 'RustDock Settings' } 8
    if ($window) { Start-Sleep -Milliseconds 600 }
    $window
}

function Close-Settings($Run) {
    $window = Get-ProcessWindow $Run.Id 'RustDock Settings'
    if ($window) {
        [void][TestNative]::PostMessageW($window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        [void](Wait-Until { -not (Get-ProcessWindow $Run.Id 'RustDock Settings') } 3)
    }
}

function Scroll-Page([IntPtr] $Settings, [int] $Notches) {
    $rect = Get-Rect $Settings
    $x = [int]($rect.Left + 0.3 * ($rect.Right - $rect.Left))
    $y = [int]($rect.Top + 0.5 * ($rect.Bottom - $rect.Top))
    if ([TestNative]::RootWindowAt($x, $y) -ne $Settings) { return }
    [TestNative]::Wheel($x, $y, $Notches)
    Start-Sleep -Milliseconds 300
}

# Slint leaves rows outside the scrolled viewport out of the UI Automation tree, so the page is
# scrolled until the control appears.
function Find-InView([IntPtr] $Settings, [string] $Name, [string[]] $Types) {
    $root = $Uia::FromHandle($Settings)
    foreach ($direction in -4, 4) {
        for ($step = 0; $step -lt 10; $step++) {
            foreach ($type in $Types) {
                $found = Find-Element $root $Name $type 0.4
                if ($found -and -not $found.Current.IsOffscreen) { return $found }
            }
            Scroll-Page $Settings $direction
        }
    }
    $null
}

function Find-Switch($Settings) {
    Find-InView $Settings 'Start with Windows' @('Button', 'CheckBox')
}

function Read-Autostart($Run, [string] $What) {
    $settings = Show-Settings $Run
    if (-not $settings) {
        Add-Check "the settings window opens ($What)" $false
        return $null
    }
    $switch = Find-Switch $settings
    $root = $Uia::FromHandle($settings)
    [pscustomobject]@{
        Window = $settings
        Switch = $switch
        On     = if ($switch) { Get-ToggleState $switch }
        Disabled = Find-TextContaining $root 'disabled in Task Scheduler'
        Other  = Find-TextContaining $root 'different copy of RustDock'
    }
}

function Type-Digits($Settings, [string] $Name, [string] $Digits) {
    $field = Find-InView $Settings $Name @('Spinner')
    if (-not $field) { return $false }
    $box = $field.Current.BoundingRectangle
    $x = [int]($box.X + 40)
    $y = [int]($box.Y + $box.Height / 2)
    if ([TestNative]::RootWindowAt($x, $y) -ne $Settings) {
        Add-Check "the $Name field is under the click point" $false 'typing skipped'
        return $false
    }
    [TestNative]::Click($x, $y)
    Start-Sleep -Milliseconds 200
    if ([TestNative]::GetForegroundWindow() -ne $Settings) {
        Add-Check "the settings window has the foreground before typing ($Name)" $false 'typing skipped'
        return $false
    }
    [TestNative]::KeyChord($VK_CONTROL, $VK_A)
    foreach ($digit in $Digits.ToCharArray()) {
        [TestNative]::TypeKey([byte]($VK_NUMPAD0 + [int]::Parse([string]$digit)))
        Start-Sleep -Milliseconds 60
    }
    $true
}

function Get-Config {
    Get-Content -LiteralPath $config -Raw | ConvertFrom-Json
}

function Start-Dock([string] $Name) {
    $log = Join-Path $work "$Name.log"
    $process = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $ready = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
    Start-Sleep -Milliseconds 500
    [pscustomobject]@{ Process = $process; Id = $process.Id; Log = $log; Ready = [bool]$ready }
}

function Start-Registered($Entry) {
    Start-Process -FilePath $Entry.Path -ArgumentList $Entry.Arguments -WorkingDirectory (Join-Path $env:SystemRoot 'System32') -PassThru
}

function Get-OwnProcesses {
    @(Get-Process -Name 'rdsession' -ErrorAction SilentlyContinue | Where-Object { -not $_.HasExited })
}

function Format-Processes {
    (Get-OwnProcesses | ForEach-Object { "pid=$($_.Id) threads=$($_.Threads.Count)" }) -join '; '
}

$monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=(\d+) bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$screenBounds = [pscustomobject]@{ Left = [int]$Matches[5]; Top = [int]$Matches[6]; Right = [int]$Matches[5] + [int]$Matches[3]; Bottom = [int]$Matches[6] + [int]$Matches[4] }
$workArea = [pscustomobject]@{ Width = [int]$Matches[7]; Height = [int]$Matches[8]; Left = [int]$Matches[9]; Top = [int]$Matches[10] }
$monitorId = $Matches[11]
Write-Host "== $monitorName"

$copy = Join-Path $work 'rdsession.exe'
Copy-Item -LiteralPath $Exe -Destination $copy
$config = Join-Path $work 'config.json'
@{
    log_level = 'info'
    dock      = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom' }
    items     = @(@{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } })
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$expectedArguments = '--config "{0}"' -f $config
$realTaskBefore = Get-TaskXml $REAL_TASK

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$first = $null
$login = $null
try {
    Add-Check 'the release build is a GUI-subsystem program' ((Get-Subsystem $copy) -eq 2)

    Write-Host '-- autostart switch'
    $first = Start-Dock 'first'
    Add-Check 'starts and verifies its placement' $first.Ready
    Add-Check 'no startup task exists before the switch is used' (@(Get-TestTasks).Count -eq 0)

    $state = Read-Autostart $first 'initial'
    Add-Check 'the settings window exposes the autostart switch' ([bool]($state -and $state.Switch))
    if ($state) {
        $settingsStyle = [TestNative]::GetWindowLong($state.Window, $GWL_EXSTYLE)
        Add-Check 'the settings window keeps its taskbar button' (($settingsStyle -band 0x80) -eq 0) ('ex_style=0x{0:X}' -f $settingsStyle)
    }
    if ($state -and $state.Switch) {
        Add-Check 'the switch starts off with no note' (($state.On -eq $false) -and -not $state.Disabled -and -not $state.Other) "on=$($state.On)"
        [void](Invoke-Element $state.Switch $state.Window 'the autostart switch')
        $entry = Wait-Until { $found = @(Get-TestTasks); if ($found.Count -eq 1) { $found[0] } } 4
        Add-Check 'switching on registers exactly one task' ([bool]$entry)
        if ($entry) {
            Add-Check 'the task runs this copy' ($entry.Path -ieq $copy) "path=$($entry.Path)"
            Add-Check 'the task passes this config' ($entry.Arguments -ieq $expectedArguments) "arguments=$($entry.Arguments)"
            Add-Check 'the task name is scoped to the config, not the shared RustDock name' ($entry.Name -match '^RustDock\.[0-9a-f]{16}$') "name=$($entry.Name)"
            Add-Check 'the task is enabled' $entry.Enabled
            $problems = Get-TaskProblems $entry
            Add-Check 'the task has a logon trigger for this user only, no delay, least privilege, priority 4, no time limit, battery allowed' (-not $problems) $problems
        }
        $state = Read-Autostart $first 'after switching on'
        Add-Check 'the switch reads on after switching on' ($state -and $state.On -eq $true -and -not $state.Other -and -not $state.Disabled)

        [void](Invoke-Element $state.Switch $state.Window 'the autostart switch')
        Add-Check 'switching off deletes the task' ([bool](Wait-Until { @(Get-TestTasks).Count -eq 0 } 4))

        [void](Invoke-Element $state.Switch $state.Window 'the autostart switch')
        $entry = Wait-Until { $found = @(Get-TestTasks); if ($found.Count -eq 1) { $found[0] } } 4
        Add-Check 'switching on again registers the task again' ([bool]$entry)
        Close-Settings $first
    }

    Write-Host '-- the settings follow Task Scheduler'
    if ($entry) {
        $name = $entry.Name

        $taskRoot.DeleteTask($name, 0)
        $state = Read-Autostart $first 'task deleted outside'
        Add-Check 'a task deleted outside RustDock reads as off' ($state -and $state.On -eq $false -and -not $state.Disabled)

        Register-OutsideTask $name $copy $expectedArguments
        $state = Read-Autostart $first 'task added outside'
        Add-Check 'a task added outside RustDock reads as on' ($state -and $state.On -eq $true -and -not $state.Other -and -not $state.Disabled)

        Register-OutsideTask $name (Join-Path $work 'other\rustdock.exe') $expectedArguments
        $state = Read-Autostart $first 'another copy registered'
        Add-Check 'a task for another copy reads as on and says so' ($state -and $state.On -eq $true -and [bool]$state.Other) "note='$($state.Other)'"

        Register-OutsideTask $name $copy $expectedArguments
        $outside = $taskRoot.GetTask($name)
        $outside.Enabled = $false
        $state = Read-Autostart $first 'disabled in Task Scheduler'
        Add-Check 'a task disabled in Task Scheduler reads as off and says so' ($state -and $state.On -eq $false -and [bool]$state.Disabled) "note='$($state.Disabled)'"
        if ($state -and $state.Switch) {
            [void](Invoke-Element $state.Switch $state.Window 'the autostart switch')
            $entry = Wait-Until { $found = @(Get-TestTasks); if ($found.Count -eq 1 -and $found[0].Enabled) { $found[0] } } 4
            Add-Check 'switching on again enables the task' ([bool]$entry)
            if ($entry) {
                Add-Check 'the task is back to this copy and config' (($entry.Path -ieq $copy) -and ($entry.Arguments -ieq $expectedArguments)) "path=$($entry.Path) arguments=$($entry.Arguments)"
                $problems = Get-TaskProblems $entry
                Add-Check 'switching on again restores the task settings' (-not $problems) $problems
            }
            $state = Read-Autostart $first 'after re-enabling'
            Add-Check 'the switch reads on once the task is enabled' ($state -and $state.On -eq $true -and -not $state.Disabled)
        }
        Close-Settings $first
    }

    Write-Host '-- quit'
    $menu = Open-BackgroundMenu $first
    if ($menu) {
        $menuStyle = [TestNative]::GetWindowLong($menu, $GWL_EXSTYLE)
        Add-Check 'the menu is not an Alt+Tab or taskbar entry' ((($menuStyle -band 0x80) -ne 0) -and (($menuStyle -band 0x40000) -eq 0)) ('ex_style=0x{0:X}' -f $menuStyle)
        [void](Invoke-MenuEntry $menu 'Quit RustDock')
        $exited = Wait-Until { $first.Process.HasExited } 6
        Add-Check '"Quit RustDock" ends the process' ([bool]$exited) "exit_code=$(if ($first.Process.HasExited) { $first.Process.ExitCode })"
        Add-Check 'the exit code is zero' ($first.Process.HasExited -and $first.Process.ExitCode -eq 0)
        Add-Check 'quitting leaves no RustDock process behind' ((Get-OwnProcesses).Count -eq 0) "running: $(Format-Processes)"
        $text = Get-Content -LiteralPath $first.Log -Raw
        Add-Check 'the quit is logged as an orderly shutdown' ($text -match 'shutting down reason="quit" orderly=true')
        Add-Check 'the first run logged no warnings, errors or panics' ($text -notmatch ' (WARN|ERROR) |panicked') (($text -split "`n" | Where-Object { $_ -match ' (WARN|ERROR) |panicked' } | Select-Object -First 2) -join ' | ')
    }
    if (-not $first.Process.HasExited) { Stop-Process -Id $first.Id -Force; Start-Sleep -Milliseconds 500 }

    Write-Host '-- sign-in'
    $registered = @(Get-TestTasks)
    Add-Check 'the task survives quitting' ($registered.Count -eq 1)
    if ($registered.Count -eq 1) {
        Remove-Item -LiteralPath (Join-Path $work 'logs') -Recurse -Force -ErrorAction SilentlyContinue
        [void]$registered[0].Task.Run($null)
        $started = Wait-Until { (Get-FileLog) -match 'placement verified' } 15
        Add-Check 'running the task starts the dock' ([bool]$started)
        $login = Wait-Until { $found = @(Get-OwnProcesses); if ($found.Count -eq 1) { $found[0] } } 3
        Add-Check 'the task started exactly one dock process' ([bool]$login) "running: $(Format-Processes)"
        if (-not $login) { throw 'the dock started by the task was not found' }
        $null = $login.Handle
        Add-Check 'Task Scheduler reports the task as running' ((Get-TaskState $registered[0].Name) -eq $TASK_STATE_RUNNING) "state=$(Get-TaskState $registered[0].Name)"
        Add-Check 'the dock started by the task runs at normal priority' ($login.PriorityClass -eq [Diagnostics.ProcessPriorityClass]::Normal) "priority=$($login.PriorityClass)"
        $log = Get-FileLog
        Add-Check 'the dock starts on the configured monitor' ($log -match [regex]::Escape("placement verified monitor=$monitorId")) $monitorName
        $dock = [TestNative]::FindProcessWindow([uint32]$login.Id, '', 'RustDock')
        $rect = if ($dock -ne [IntPtr]::Zero) { Get-Rect $dock }
        Add-Check 'the dock window lies inside that monitor' ($rect -and $rect.Left -ge $screenBounds.Left -and $rect.Right -le $screenBounds.Right -and $rect.Top -ge $screenBounds.Top -and $rect.Bottom -le $screenBounds.Bottom) $(if ($rect) { "dock=$($rect.Left),$($rect.Top)-$($rect.Right),$($rect.Bottom)" })
        $consoles = @([TestNative]::VisibleWindows() | Where-Object { [TestNative]::ProcessOf($_) -eq $login.Id -and [TestNative]::ClassOf($_) -in 'ConsoleWindowClass', 'CASCADIA_HOSTING_WINDOW_CLASS' })
        Add-Check 'no console window appears' ($consoles.Count -eq 0)
        $startedAgain = Start-Registered $registered[0]
        $quick = Wait-Until { $startedAgain.HasExited } 5
        Add-Check 'a second start of the same program exits at once' ([bool]$quick) "exit_code=$(if ($startedAgain.HasExited) { $startedAgain.ExitCode })"
        Add-Check 'only one dock is running' ((Get-OwnProcesses).Count -eq 1) "login_pid=$($login.Id) running: $(Format-Processes)"
    }

    Write-Host '-- session end'
    if ($login -and -not $login.HasExited) {
        $settings = Show-Settings $login
        $typed = $settings -and (Type-Digits $settings 'Trigger thickness' '5')
        Add-Check 'a number is typed into a settings field and left uncommitted' ([bool]$typed)
        $before = (Get-Config).dock.trigger_thickness
        Add-Check 'the typed number is not saved yet' ($before -ne 5) "saved=$before"
        $sink = [TestNative]::FindProcessWindow([uint32]$login.Id, 'RustDock.EventSink', '')
        Add-Check 'the event window exists' ($sink -ne [IntPtr]::Zero)
        if ($sink -ne [IntPtr]::Zero) {
            $query = [TestNative]::SendWithTimeout($sink, $WM_QUERYENDSESSION, 0, $ENDSESSION_LOGOFF, 5000)
            Add-Check 'WM_QUERYENDSESSION is answered with TRUE' ($query -eq 1) "result=$query"
            [void][TestNative]::SendWithTimeout($sink, $WM_ENDSESSION, 0, $ENDSESSION_LOGOFF, 5000)
            Start-Sleep -Milliseconds 1200
            Add-Check 'a cancelled session end leaves the dock running' (-not $login.HasExited)
            Add-Check 'a cancelled session end saves nothing' ((Get-Config).dock.trigger_thickness -eq $before)
            $watch = [Diagnostics.Stopwatch]::StartNew()
            [void][TestNative]::SendWithTimeout($sink, $WM_ENDSESSION, 1, $ENDSESSION_LOGOFF, 5000)
            $exited = Wait-Until { $login.HasExited } 5
            Add-Check 'WM_ENDSESSION ends the process by itself' ([bool]$exited) "after_ms=$([int]$watch.ElapsedMilliseconds) exit_code=$(if ($login.HasExited) { $login.ExitCode })"
            Add-Check 'the exit code is zero after a session end' ($login.HasExited -and $login.ExitCode -eq 0)
            Add-Check 'the number typed but not yet committed was saved' ((Get-Config).dock.trigger_thickness -eq 5) "saved=$((Get-Config).dock.trigger_thickness)"
            $log = Get-FileLog
            Add-Check 'the session end is logged as a quick shutdown' ($log -match 'shutting down reason="session ending" orderly=false')
            Add-Check 'no warnings, errors or panics in the signed-in run' ($log -notmatch ' (WARN|ERROR) |panicked') (($log -split "`n" | Where-Object { $_ -match ' (WARN|ERROR) |panicked' } | Select-Object -First 2) -join ' | ')
            Add-Check 'a session end leaves no RustDock process behind' ((Get-OwnProcesses).Count -eq 0) "running: $(Format-Processes)"
            $ready = Wait-Until { (Get-TaskState $registered[0].Name) -eq $TASK_STATE_READY } 5
            Add-Check 'the task is ready for the next sign-in once the dock has ended' ([bool]$ready) "state=$(Get-TaskState $registered[0].Name)"
        }
    }
}
catch {
    Add-Check 'session check' $false "$_"
}
finally {
    foreach ($run in $first, $login) {
        if ($run) {
            foreach ($title in 'RustDock Settings', 'RustDock Menu') {
                $window = Get-ProcessWindow $run.Id $title
                if ($window) { [void][TestNative]::PostMessageW($window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero) }
            }
        }
    }
    foreach ($process in Get-OwnProcesses) { Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue }
    Remove-TestTasks
    Add-Check 'the cleanup removed every test task' (@(Get-TestTasks).Count -eq 0)
    Add-Check 'the real RustDock task was not touched' ((Get-TaskXml $REAL_TASK) -eq $realTaskBefore)
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
