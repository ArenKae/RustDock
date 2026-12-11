param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\handoff-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdhandoff.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
. (Join-Path $PSScriptRoot 'TestWindows.ps1')
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_CLOSE = 0x0010
$VK_LWIN = 0x5B
$VK_ESCAPE = 0x1B
$TILE = 52
$SPACING = 8
$PADDING = 8
$PROBE_TITLE = 'RustDock Handoff Probe'

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Case, [string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Case = $Case; Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  [{0}] {1}: {2} {3}" -f $Case, $result, $Name, $Detail)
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

function Get-ProcessName([IntPtr] $Window) {
    $process = Get-Process -Id ([TestNative]::ProcessOf($Window)) -ErrorAction SilentlyContinue
    if ($process) { $process.ProcessName } else { '' }
}

function Get-ForegroundText {
    $foreground = [TestNative]::GetForegroundWindow()
    "foreground=$([TestNative]::ClassOf($foreground)) '$([TestNative]::TitleOf($foreground))' app=$(Get-ProcessName $foreground)"
}

function Test-StartMenuForeground {
    (Get-ProcessName ([TestNative]::GetForegroundWindow())) -in @('StartMenuExperienceHost', 'SearchApp', 'SearchUI', 'ShellExperienceHost')
}

function Close-StartMenu {
    if (Test-StartMenuForeground) {
        [TestNative]::TypeKey($VK_ESCAPE)
        [void](Wait-Until { -not (Test-StartMenuForeground) } 2)
    }
}

function Get-ProbeLines {
    if (Test-Path $probeLog) { @(Get-Content -LiteralPath $probeLog) } else { @() }
}

$monitors = @(& $copy --list-monitors | Out-String -Stream)
$monitorLine = $monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=(\d+) bounds=\d+x(\d+)@-?\d+,(-?\d+) work=\d+x\d+@(-?\d+),(-?\d+) id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$scale = [int]$Matches[2] / 96
$monitorBottom = [int]$Matches[4] + [int]$Matches[3]
$workLeft = [int]$Matches[5]
$workTop = [int]$Matches[6]
$monitorId = $Matches[7]
Write-Host "== dock monitor $monitorName at $([int]($scale * 100))%"

$csc = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$probeExe = Join-Path $work 'handoff-probe.exe'
$built = & $csc /nologo /target:winexe "/out:$probeExe" /r:System.Windows.Forms.dll /r:System.Drawing.dll (Join-Path $PSScriptRoot 'HandoffProbe.cs') | Out-String
if (-not (Test-Path $probeExe)) { throw "the probe app did not build: $built" }
$probeLog = Join-Path $work 'probe.log'

$items = @(
    @{ id = 1; label = 'Handoff'; target = @{ kind = 'executable'; path = $probeExe; args = "handoff `"$probeLog`"" } },
    @{ id = 2; label = 'Quiet'; target = @{ kind = 'executable'; path = $probeExe; args = '--exit' } }
)
$configPath = Join-Path $work 'config.json'
@{ dock = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom'; behavior = 'raise_on_hover' }; items = $items } |
    ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $configPath
$log = Join-Path $work 'rustdock.log'

$NOTEPAD_KEY = 'HKCU:\Software\Microsoft\Notepad'
$NOTEPAD_VALUES = 'iWindowPosX', 'iWindowPosY', 'iWindowPosDX', 'iWindowPosDY'
$notepadSaved = $null
if (Test-Path $NOTEPAD_KEY) {
    $notepadSaved = Get-ItemProperty $NOTEPAD_KEY | Select-Object $NOTEPAD_VALUES
}

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$rustdock = $null
$probe = $null
$notepad = $null
try {
    $rustdock = Start-Process -FilePath $copy -ArgumentList @('--config', $configPath) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
    Add-Check 'setup' 'the dock starts and verifies its placement' ([bool]$verified)
    $dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
    $dockRect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($dock, [ref] $dockRect)
    $centerY = [int](($dockRect.Top + $dockRect.Bottom) / 2)
    $edgeY = $monitorBottom - 1

    $probe = Start-Process -FilePath $probeExe -ArgumentList @('handoff', "`"$probeLog`"", ($workLeft + 80), ($workTop + 80), 520, 320) -PassThru
    $probeWindow = Wait-ForWindow { [TestNative]::FindProcessWindow([uint32]$probe.Id, '', $PROBE_TITLE) }
    Add-Check 'setup' 'the running instance shows its window' ($probeWindow -ne [IntPtr]::Zero)

    $notepad = Start-HiddenNotepad -Left ($workLeft + 700) -Top ($workTop + 80) -Width 600 -Height 400
    $notepadPoint = [pscustomobject]@{ X = $workLeft + 1000; Y = $workTop + 300 }

    function Set-NotepadForeground([string] $Case) {
        if ([TestNative]::GetForegroundWindow() -ne $notepad.Window) {
            if ([TestNative]::RootWindowAt($notepadPoint.X, $notepadPoint.Y) -eq $notepad.Window) {
                [TestNative]::Click($notepadPoint.X, $notepadPoint.Y)
            }
        }
        $ready = Wait-Until { [TestNative]::GetForegroundWindow() -eq $notepad.Window } 3
        Add-Check $Case 'Notepad has the foreground first' ([bool]$ready) (Get-ForegroundText)
        [bool]$ready
    }

    function Invoke-DockClick([string] $Case, [int] $Index) {
        $tileX = $dockRect.Left + [int][math]::Round($scale * ($PADDING + $Index * ($TILE + $SPACING) + $TILE / 2))
        $before = [TestNative]::GetForegroundWindow()
        [TestNative]::MovePointer($tileX, $edgeY)
        [void](Wait-Until { [TestNative]::RootWindowAt($tileX, $centerY) -eq $dock } 3)
        [TestNative]::MovePointer($tileX, $centerY)
        Start-Sleep -Milliseconds 400
        Add-Check $Case 'hovering the dock leaves the foreground alone' ([TestNative]::GetForegroundWindow() -eq $before) (Get-ForegroundText)
        if ([TestNative]::RootWindowAt($tileX, $centerY) -ne $dock) {
            Add-Check $Case 'the tile is the window under the click point' $false 'click skipped'
            return $false
        }
        [TestNative]::Click($tileX, $centerY)
        $true
    }

    function Test-Handoff([string] $Case, [switch] $StartMenu) {
        try {
            if (-not (Set-NotepadForeground $Case)) { return }
            if ($StartMenu) {
                [TestNative]::TypeKey($VK_LWIN)
                $opened = Wait-Until { Test-StartMenuForeground } 3
                Add-Check $Case 'the Windows key opens the Start menu' ([bool]$opened) (Get-ForegroundText)
                if (-not $opened) { return }
                Start-Sleep -Milliseconds 500
            }
            $sent = (Get-ProbeLines).Count
            if (-not (Invoke-DockClick $Case 0)) { return }
            $front = Wait-Until { [TestNative]::GetForegroundWindow() -eq $probeWindow } 5
            $lines = Get-ProbeLines
            $answer = if ($lines.Count -gt $sent) { ($lines | Select-Object -Skip $sent) -join ' / ' } else { 'probe log: nothing new' }
            Add-Check $Case 'the running instance comes to the foreground' ([bool]$front) "$(Get-ForegroundText); $answer"
            if ($StartMenu) {
                Add-Check $Case 'the Start menu is closed' (-not (Test-StartMenuForeground))
            }
        }
        finally {
            Close-StartMenu
        }
    }

    function Test-NothingTakesOver([string] $Case, [switch] $StartMenu) {
        try {
            if (-not (Set-NotepadForeground $Case)) { return }
            if ($StartMenu) {
                [TestNative]::TypeKey($VK_LWIN)
                $opened = Wait-Until { Test-StartMenuForeground } 3
                Add-Check $Case 'the Windows key opens the Start menu' ([bool]$opened) (Get-ForegroundText)
                if (-not $opened) { return }
                Start-Sleep -Milliseconds 500
            }
            if (-not (Invoke-DockClick $Case 1)) { return }
            Start-Sleep -Milliseconds 600
            $dockHeld = [TestNative]::GetForegroundWindow() -eq $dock
            $startOpen = Test-StartMenuForeground
            $back = Wait-Until { [TestNative]::GetForegroundWindow() -eq $notepad.Window } 8
            Add-Check $Case 'the foreground returns to Notepad' ([bool]$back) "$(Get-ForegroundText); dock_held_it=$dockHeld start_menu_open_after_click=$startOpen"
            Add-Check $Case 'the dock does not keep the foreground' ([TestNative]::GetForegroundWindow() -ne $dock)
        }
        finally {
            Close-StartMenu
        }
    }

    Write-Host '== hand-off to a running instance'
    Test-Handoff 'hand-off'
    Write-Host '== hand-off with the Start menu open'
    Test-Handoff 'hand-off, Start menu' -StartMenu
    Write-Host '== a launch that never takes the foreground'
    Test-NothingTakesOver 'no window'
    Write-Host '== a launch that never takes the foreground, Start menu open'
    Test-NothingTakesOver 'no window, Start menu' -StartMenu

    $handoffs = @(Get-ProbeLines | Where-Object { $_ -eq 'hand-off sent' }).Count
    Add-Check 'summary' 'every hand-off click reached the running instance' ($handoffs -eq 2) "hand_offs=$handoffs"
    Add-Check 'summary' 'the dock is still running' (-not $rustdock.HasExited)
    $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
    Add-Check 'summary' 'no warnings, errors or panics' ($problems.Count -eq 0) (($problems | Select-Object -First 2) -join ' | ')
    $rights = @(Select-String -Path $log -SimpleMatch 'foreground rights' | ForEach-Object { ($_.Line -replace '^.*foreground rights ', '') })
    foreach ($line in $rights) { Write-Host "  log: $line" }
    $returns = @(Select-String -Path $log -Pattern 'foreground (returned|kept)' | ForEach-Object Line)
    foreach ($line in $returns) { Write-Host "  log: $line" }
}
catch {
    Add-Check 'scenario' 'handoff check' $false "$_"
}
finally {
    Close-StartMenu
    if ($null -ne $rustdock -and -not $rustdock.HasExited) {
        Stop-Process -Id $rustdock.Id -Force
    }
    if ($null -ne $notepad) {
        [void][TestNative]::PostMessageW($notepad.Window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 400
        if (-not $notepad.Process.HasExited) { Stop-Process -Id $notepad.Process.Id -Force }
    }
    Get-Process -Name 'handoff-probe' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $probeExe } |
        Stop-Process -Force
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
    if ($null -ne $notepadSaved) {
        foreach ($name in $NOTEPAD_VALUES) {
            Set-ItemProperty $NOTEPAD_KEY $name $notepadSaved.$name
        }
    }
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
