param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [int] $Monitor = 0,
    [switch] $IncludeTaskManager
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\launch-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName System.Drawing

$WM_CLOSE = 0x0010
$TILE = 52
$SPACING = 8
$PADDING = 8
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  {0}: {1} {2}" -f $result, $Name, $Detail)
}

function Wait-Until([scriptblock] $Condition, [int] $TimeoutSeconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        $value = & $Condition
        if ($value) {
            return $value
        }
        Start-Sleep -Milliseconds 150
    }
    $null
}

function Get-NewWindow([IntPtr[]] $Before, [scriptblock] $Match, [int] $TimeoutSeconds = 8) {
    Wait-Until {
        foreach ($window in [TestNative]::VisibleWindows()) {
            if ($Before -notcontains $window -and (& $Match $window)) {
                return $window
            }
        }
    } $TimeoutSeconds
}

function Get-ProcessName([IntPtr] $Window) {
    $process = Get-Process -Id ([TestNative]::ProcessOf($Window)) -ErrorAction SilentlyContinue
    if ($process) { $process.ProcessName } else { '' }
}

function Get-Description($Window, [switch] $WithApp) {
    if ($null -eq $Window -or $Window -eq [IntPtr]::Zero) {
        return 'window=none'
    }
    $description = "title='$([TestNative]::TitleOf($Window))'"
    if ($WithApp) {
        $description += " app=$(Get-ProcessName $Window)"
    }
    $description
}

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Save-Region($Rect, [string] $Path) {
    $width = $Rect.Right - $Rect.Left
    $height = $Rect.Bottom - $Rect.Top
    $bitmap = [System.Drawing.Bitmap]::new($width, $height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($Rect.Left, $Rect.Top, 0, 0, $bitmap.Size)
        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Close-Window($Window) {
    if ($null -ne $Window -and $Window -ne [IntPtr]::Zero -and [TestNative]::IsWindow($Window)) {
        [void][TestNative]::PostMessageW($Window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    }
}

$monitors = @(& $Exe --list-monitors | Out-String -Stream)
$monitorLine = $monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'dpi=(\d+) bounds=\S+ work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$scale = [int]$Matches[1] / 96
$monitorWidth = [int]$Matches[2]
$monitorHeight = [int]$Matches[3]
$workLeft = [int]$Matches[4]
$workTop = [int]$Matches[5]
$monitorId = $Matches[6]
$primaryLine = $monitors | Where-Object { $_ -match 'primary=true' }
$systemScale = if ($primaryLine -match 'dpi=(\d+)') { [int]$Matches[1] / 96 } else { 1 }

# Notepad opens where it was last closed, which on this machine is the primary monitor. Its saved
# position is in system-DPI units; it is pointed at the test monitor for this run and put back.
$NOTEPAD_KEY = 'HKCU:\Software\Microsoft\Notepad'
$NOTEPAD_VALUES = 'iWindowPosX', 'iWindowPosY', 'iWindowPosDX', 'iWindowPosDY'
$notepadSaved = $null
if (Test-Path $NOTEPAD_KEY) {
    $notepadSaved = Get-ItemProperty $NOTEPAD_KEY | Select-Object $NOTEPAD_VALUES
    Set-ItemProperty $NOTEPAD_KEY iWindowPosX ([int](($workLeft + 100) / $systemScale))
    Set-ItemProperty $NOTEPAD_KEY iWindowPosY ([int](($workTop + 100) / $systemScale))
    Set-ItemProperty $NOTEPAD_KEY iWindowPosDX 700
    Set-ItemProperty $NOTEPAD_KEY iWindowPosDY 450
}

$text = Join-Path $work 'hello.ini'
Set-Content -LiteralPath $text -Value '; RustDock launch check'
$folder = Join-Path $work 'Sample Folder'
New-Item -ItemType Directory -Force -Path $folder | Out-Null
Set-Content -LiteralPath (Join-Path $folder 'readme.txt') -Value 'inside the sample folder'

$items = [System.Collections.Generic.List[object]]::new()
$items.Add(@{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } })
$items.Add(@{ id = 3; label = 'Hello Ini'; target = @{ kind = 'file'; path = $text } })
$items.Add(@{ id = 4; label = 'Sample Folder'; target = @{ kind = 'folder'; path = $folder; open_as = 'explorer' } })
$items.Add(@{ id = 5; label = 'Missing App'; target = @{ kind = 'executable'; path = 'C:\RustDock-missing\nothing.exe' } })
if ($IncludeTaskManager) {
    $items.Add(@{ id = 2; label = 'Task Manager'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\Taskmgr.exe' } })
}
$config = @{ dock = @{ monitor = @{ device_path = $monitorId }; edge = 'bottom' }; items = $items }
$configPath = Join-Path $work 'config.json'
$config | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $configPath

$log = Join-Path $work 'rustdock.log'
$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$rustdock = $null
$taskManagerWasRunning = [bool](Get-Process -Name Taskmgr -ErrorAction SilentlyContinue)
try {
    $rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $configPath) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
    Add-Check 'dock starts and verifies its placement' ([bool]$verified)
    $dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
    $dockRect = Get-Rect $dock
    [void][TestNative]::RaiseWithoutActivating($dock)
    Start-Sleep -Milliseconds 300
    Save-Region $dockRect (Join-Path $work 'dock.png')
    $centerY = [int](($dockRect.Top + $dockRect.Bottom) / 2)

    function Get-TileX([int] $Index) {
        $dockRect.Left + [int][math]::Round($scale * ($PADDING + $Index * ($TILE + $SPACING) + $TILE / 2))
    }

    $index = 0
    foreach ($item in $items) {
        $label = $item.label
        $tileX = Get-TileX $index
        $index++
        [void][TestNative]::RaiseWithoutActivating($dock)
        Start-Sleep -Milliseconds 200
        if ([TestNative]::RootWindowAt($tileX, $centerY) -ne $dock) {
            Add-Check "$label tile is the window under the click point" $false 'click skipped'
            continue
        }
        $before = [TestNative]::VisibleWindows()
        [TestNative]::Click($tileX, $centerY)
        switch ($item.id) {
            1 {
                $window = Get-NewWindow $before { param($w) (Get-ProcessName $w) -eq 'notepad' }
                $focused = Wait-Until { [TestNative]::GetForegroundWindow() -eq $window } 3
                Add-Check "$label opens and takes the foreground" ($null -ne $window -and [bool]$focused) (Get-Description $window)
                Close-Window $window
            }
            2 {
                $window = Wait-Until {
                    $foreground = [TestNative]::GetForegroundWindow()
                    if ((Get-ProcessName $foreground) -eq 'Taskmgr') { $foreground }
                } 10
                Add-Check "$label opens and takes the foreground" ($null -ne $window) (Get-Description $window)
                if (-not $taskManagerWasRunning) {
                    Close-Window $window
                }
            }
            3 {
                $window = Get-NewWindow $before { param($w) [TestNative]::TitleOf($w) -like '*hello*' }
                $focused = Wait-Until { [TestNative]::GetForegroundWindow() -eq $window } 3
                Add-Check "$label opens in its default app and takes the foreground" ($null -ne $window -and [bool]$focused) (Get-Description $window -WithApp)
                Close-Window $window
            }
            4 {
                $window = Get-NewWindow $before { param($w) [TestNative]::TitleOf($w) -eq 'Sample Folder' }
                $focused = Wait-Until { [TestNative]::GetForegroundWindow() -eq $window } 3
                Add-Check "$label opens in Explorer and takes the foreground" ($null -ne $window -and [bool]$focused) (Get-Description $window -WithApp)
                Close-Window $window
            }
            5 {
                $dialog = Wait-Until { $found = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '#32770', ''); if ($found -ne [IntPtr]::Zero) { $found } } 8
                Add-Check "$label shows the Shell's error dialog" ($null -ne $dialog) (Get-Description $dialog)
                if ($dialog) {
                    $box = Get-Rect $dialog
                    $centerX = ($box.Left + $box.Right) / 2
                    $centerY = ($box.Top + $box.Bottom) / 2
                    $workRight = $workLeft + $monitorWidth
                    $workBottom = $workTop + $monitorHeight
                    Add-Check "the error dialog opens on the dock's monitor" ($centerX -ge $workLeft -and $centerX -le $workRight -and $centerY -ge $workTop -and $centerY -le $workBottom) ("center={0},{1} monitor_work={2},{3}-{4},{5}" -f [int]$centerX, [int]$centerY, $workLeft, $workTop, $workRight, $workBottom)
                }
                Close-Window $dialog
                $logged = Wait-Until { Select-String -Path $log -SimpleMatch 'launch failed' -Quiet } 5
                Add-Check "$label failure is logged" ([bool]$logged)
                Add-Check 'rustdock survives the failed launch' (-not $rustdock.HasExited)
            }
        }
        $released = Wait-Until { [TestNative]::GetForegroundWindow() -ne $dock } 6
        Add-Check "the dock does not keep the foreground ($label)" ([bool]$released)
        Start-Sleep -Milliseconds 600
    }

    $launched = @(Select-String -Path $log -Pattern ' launched ').Count
    Add-Check 'every successful launch is logged' ($launched -ge ($items.Count - 1)) "launched_lines=$launched"
}
catch {
    Add-Check 'launch check' $false "$_"
}
finally {
    if ($null -ne $rustdock -and -not $rustdock.HasExited) {
        Stop-Process -Id $rustdock.Id -Force
    }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
    if ($null -ne $notepadSaved) {
        foreach ($name in $NOTEPAD_VALUES) {
            Set-ItemProperty $NOTEPAD_KEY $name $notepadSaved.$name
        }
    }
}

$taskManagerLeftOpen = $IncludeTaskManager -and (-not $taskManagerWasRunning) -and [bool](Get-Process -Name Taskmgr -ErrorAction SilentlyContinue)
if ($taskManagerLeftOpen) {
    Write-Host 'note: Task Manager runs elevated and could not be closed from this script'
}
$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed, dock screenshot: $(Join-Path $work 'dock.png')"
