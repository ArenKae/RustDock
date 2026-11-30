param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0,
    [int] $Cycles = 200,
    [int] $BigCount = 5000,
    [ValidateRange(1, 5)] [int] $NameLines = 1
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\stack-check'
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName System.Drawing
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_CLOSE = 0x0010
$VK_ESCAPE = 0x1B
$TILE_PADDING = 2
$DOCK_PADDING = 8
$SPACING = 8
$ICON = 48
$STACK_PADDING = 12
$STACK_HEADER = 44
$CELL_WIDTH = 96
$NAME_LINE = 15
$CELL_FRAME = 20
$CELL_HEIGHT = $ICON + $CELL_FRAME + $NameLines * $NAME_LINE + 1
$STACK_TITLE = 'RustDock Stack'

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

function Get-LogLines([string] $Pattern) {
    @(Select-String -Path $log -Pattern $Pattern | ForEach-Object Line)
}

function Get-LastField([string] $Pattern, [string] $Field) {
    $line = Get-LogLines $Pattern | Select-Object -Last 1
    if ($line -match "$Field=`"?([^`" ]+)") { $Matches[1] } else { $null }
}

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Save-Region($Rect, [string] $Path) {
    $bitmap = [System.Drawing.Bitmap]::new($Rect.Right - $Rect.Left, $Rect.Bottom - $Rect.Top)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($Rect.Left, $Rect.Top, 0, 0, $bitmap.Size)
        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
    Write-Host "    screenshot: $Path"
}

function Get-Stack {
    $window = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', $STACK_TITLE)
    if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } else { $null }
}

function Wait-StackGone([double] $TimeoutSeconds = 3) {
    [bool](Wait-Until { -not (Get-Stack) } $TimeoutSeconds)
}

function Invoke-GuardedClick([int] $X, [int] $Y, [IntPtr] $Expected, [string] $What) {
    if ([TestNative]::RootWindowAt($X, $Y) -ne $Expected) {
        Add-Check "$What is under the click point" $false 'click skipped'
        return $false
    }
    [TestNative]::Click($X, $Y)
    $true
}

function Get-TilePoint([int] $Index) {
    $x = $dockRect.Left + [int][math]::Round($scale * ($DOCK_PADDING + $Index * ($ICON + 2 * $TILE_PADDING + $SPACING) + $TILE_PADDING + $ICON / 2))
    [pscustomobject]@{ X = $x; Y = [int](($dockRect.Top + $dockRect.Bottom) / 2) }
}

function Open-Stack([int] $Index, [string] $What) {
    [void][TestNative]::RaiseWithoutActivating($dock)
    Start-Sleep -Milliseconds 120
    $point = Get-TilePoint $Index
    $shown = (Get-LogLines 'stack shown').Count
    if (-not (Invoke-GuardedClick $point.X $point.Y $dock "$What tile")) {
        return $null
    }
    $stack = Wait-Until { Get-Stack } 5
    [void](Wait-Until { (Get-LogLines 'stack shown').Count -gt $shown } 5)
    $stack
}

function Close-ByToggle([int] $Index, [string] $What) {
    $point = Get-TilePoint $Index
    if (Invoke-GuardedClick $point.X $point.Y $dock "$What tile") {
        Wait-StackGone
    }
    else {
        $false
    }
}

function Close-ByEscape([IntPtr] $Stack) {
    if ([TestNative]::GetForegroundWindow() -ne $Stack) {
        Add-Check 'stack is the foreground window before Esc' $false 'Esc skipped'
        return $false
    }
    [TestNative]::TypeKey($VK_ESCAPE)
    Wait-StackGone
}

function Test-StackSize([IntPtr] $Stack, [string] $What) {
    $columns = [int](Get-LastField 'stack opened' 'columns')
    $tiles = [int](Get-LastField 'stack opened' 'entries')
    if ([int](Get-LastField 'stack opened' 'total') -gt $tiles) { $tiles++ }
    $rows = [math]::Max(1, [int][math]::Ceiling($tiles / $columns))
    $stackScale = [TestNative]::GetDpiForWindow($Stack) / 96
    $rect = Get-Rect $Stack
    $expectedWidth = [int][math]::Round($stackScale * (2 * $STACK_PADDING + $columns * $CELL_WIDTH))
    $expectedHeight = [int][math]::Round($stackScale * ($STACK_HEADER + $rows * $CELL_HEIGHT + $STACK_PADDING))
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    Add-Check "$What has the size its grid needs at $NameLines name line(s)" ([math]::Abs($width - $expectedWidth) -le 1 -and [math]::Abs($height - $expectedHeight) -le 1) "size=${width}x${height} expected=${expectedWidth}x${expectedHeight} columns=$columns rows=$rows"
    Add-Check "$What reports the configured name lines" ((Get-LastField 'stack opened' 'name_lines') -eq "$NameLines") "name_lines=$(Get-LastField 'stack opened' 'name_lines')"
}

function New-Folders {
    $big = Join-Path $work 'Big Folder'
    $existing = if (Test-Path $big) { @(Get-ChildItem -LiteralPath $big -File).Count } else { 0 }
    if ($existing -ne $BigCount) {
        if (Test-Path $big) { Remove-Item -LiteralPath $big -Recurse -Force }
        New-Item -ItemType Directory -Path $big | Out-Null
        for ($index = 1; $index -le $BigCount; $index++) {
            [IO.File]::WriteAllText((Join-Path $big ("file{0}.txt" -f $index)), 'x')
        }
        foreach ($name in 'Archive', 'Projects', 'Photos') {
            New-Item -ItemType Directory -Path (Join-Path $big $name) | Out-Null
        }
    }

    $small = Join-Path $work 'Small Folder'
    if (Test-Path $small) { Remove-Item -LiteralPath $small -Recurse -Force }
    New-Item -ItemType Directory -Path (Join-Path $small 'Sub Folder') | Out-Null
    foreach ($name in 'alpha.txt', 'beta.md', 'notes 2.txt', 'notes 10.txt', 'secret.txt') {
        [IO.File]::WriteAllText((Join-Path $small $name), 'x')
    }
    [IO.File]::SetAttributes((Join-Path $small 'secret.txt'), [IO.FileAttributes]::Hidden)

    $long = Join-Path $work 'Long Names'
    if (Test-Path $long) { Remove-Item -LiteralPath $long -Recurse -Force }
    New-Item -ItemType Directory -Path $long | Out-Null
    foreach ($name in 'Quarterly financial report final version reviewed by finance.pdf',
        'ThisIsAVeryLongFileNameWithoutAnySpacesAtAll_backup_2026.tar.gz',
        'An extremely long document title that needs far more room than a narrow tile can ever give it.docx',
        'notes.txt') {
        [IO.File]::WriteAllText((Join-Path $long $name), 'x')
    }
    [pscustomobject]@{ Big = $big; Small = $small; Long = $long }
}

$folders = New-Folders
$monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=(\d+) .* work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$scale = [int]$Matches[2] / 96
$work_area = [pscustomobject]@{ Width = [int]$Matches[3]; Height = [int]$Matches[4]; Left = [int]$Matches[5]; Top = [int]$Matches[6] }
$monitorId = $Matches[7]
Write-Host "== $monitorName at $([int]($scale * 100))%"

$items = @(
    @{ id = 1; label = 'Big Folder'; target = @{ kind = 'folder'; path = $folders.Big; open_as = 'stack' } },
    @{ id = 2; label = 'Small Folder'; target = @{ kind = 'folder'; path = $folders.Small; open_as = 'stack' } },
    @{ id = 3; label = 'System Volume Information'; target = @{ kind = 'folder'; path = 'C:\System Volume Information'; open_as = 'stack' } },
    @{ id = 4; label = 'Missing Folder'; target = @{ kind = 'folder'; path = 'C:\RustDock-missing\nowhere'; open_as = 'stack' } },
    @{ id = 5; label = 'Long Names'; target = @{ kind = 'folder'; path = $folders.Long; open_as = 'stack' } }
)
$config = Join-Path $work 'config.json'
@{ log_level = 'info'; dock = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom' }; stack = @{ name_lines = $NameLines }; items = $items } |
    ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$log = Join-Path $work 'rustdock.log'
Remove-Item -LiteralPath $log, "$log.err" -ErrorAction SilentlyContinue

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$rustdock = $null
$explorer = $null
try {
    $rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
    Start-Sleep -Seconds 1
    $dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
    $dockRect = Get-Rect $dock
    Add-Check 'starts and verifies its placement' ([bool]$verified)

    Write-Host '-- large folder'
    $before = [TestNative]::GetForegroundWindow()
    $stack = Open-Stack 0 'Big Folder'
    if ($stack) {
        $elapsed = [int](Get-LastField 'stack shown' 'elapsed_ms')
        Add-Check "a $BigCount-file folder opens in under 150 ms" ($elapsed -lt 150) "elapsed_ms=$elapsed listed_ms=$(Get-LastField 'stack opened' 'listed_ms')"
        $entries = [int](Get-LastField 'stack opened' 'entries')
        $total = [int](Get-LastField 'stack opened' 'total')
        Add-Check 'the list is capped with an overflow tile' (($entries -eq 60) -and ($total -eq $BigCount + 3)) "entries=$entries total=$total"
        Add-Check 'the stack takes the foreground' ([TestNative]::GetForegroundWindow() -eq $stack) "activated=$(Get-LastField 'stack shown' 'activated')"
        $stackRect = Get-Rect $stack
        Add-Check 'the stack sits above the dock' ($stackRect.Bottom -le $dockRect.Top -and $stackRect.Top -ge $work_area.Top) ("stack={0},{1}-{2},{3} dock_top={4}" -f $stackRect.Left, $stackRect.Top, $stackRect.Right, $stackRect.Bottom, $dockRect.Top)
        Start-Sleep -Milliseconds 1500
        Save-Region $stackRect (Join-Path $work 'stack-big.png')
        Add-Check 'Esc closes the stack' (Close-ByEscape $stack)
        Add-Check 'Esc gives the foreground back' ([TestNative]::GetForegroundWindow() -eq $before) ("before={0:x} after={1:x}" -f [int64]$before, [int64][TestNative]::GetForegroundWindow())
    }
    else {
        Add-Check 'the large folder stack opens' $false
    }

    Write-Host '-- unreadable folders'
    $stack = Open-Stack 2 'System Volume Information'
    if ($stack) {
        $error_line = Get-LogLines 'stack opened with an error' | Select-Object -Last 1
        Add-Check 'System Volume Information shows an error, not a crash' ($error_line -match 'Access to this folder is denied' -and -not $rustdock.HasExited) $error_line.Substring([math]::Max(0, $error_line.Length - 120))
        Start-Sleep -Milliseconds 600
        Save-Region (Get-Rect $stack) (Join-Path $work 'stack-denied.png')
        Add-Check 'a second click on the item closes the stack' (Close-ByToggle 2 'System Volume Information')
    }
    else {
        Add-Check 'the System Volume Information stack opens' $false
    }
    $stack = Open-Stack 3 'Missing Folder'
    if ($stack) {
        $error_line = Get-LogLines 'stack opened with an error' | Select-Object -Last 1
        Add-Check 'a missing folder shows an error' ($error_line -match 'This folder no longer exists')
        Add-Check 'Esc closes the error stack' (Close-ByEscape $stack)
    }

    Write-Host '-- long names'
    $stack = Open-Stack 4 'Long Names'
    if ($stack) {
        Add-Check 'the long-name folder lists its four files' (([int](Get-LastField 'stack opened' 'total')) -eq 4) "total=$(Get-LastField 'stack opened' 'total')"
        Start-Sleep -Milliseconds 1200
        Test-StackSize $stack 'the long-name stack'
        Save-Region (Get-Rect $stack) (Join-Path $work "stack-long-names-$NameLines.png")
        Add-Check 'Esc closes the long-name stack' (Close-ByEscape $stack)
    }
    else {
        Add-Check 'the long-name stack opens' $false
    }

    Write-Host '-- small folder'
    $stack = Open-Stack 1 'Small Folder'
    if ($stack) {
        Add-Check 'hidden files are left out' (([int](Get-LastField 'stack opened' 'total')) -eq 5) "total=$(Get-LastField 'stack opened' 'total') columns=$(Get-LastField 'stack opened' 'columns')"
        Test-StackSize $stack 'the small folder stack'
        Start-Sleep -Milliseconds 800
        $stackRect = Get-Rect $stack
        Save-Region $stackRect (Join-Path $work 'stack-small.png')
        $stackScale = [TestNative]::GetDpiForWindow($stack) / 96
        $x = $stackRect.Left + [int][math]::Round($stackScale * ($STACK_PADDING + $CELL_WIDTH / 2))
        $y = $stackRect.Top + [int][math]::Round($stackScale * ($STACK_HEADER + $CELL_HEIGHT / 2))
        $existing = [TestNative]::VisibleWindows()
        if (Invoke-GuardedClick $x $y $stack 'the subfolder tile') {
            $explorer = Wait-Until {
                foreach ($candidate in [TestNative]::VisibleWindows()) {
                    if ($existing -notcontains $candidate -and [TestNative]::TitleOf($candidate) -like '*Sub Folder') { return $candidate }
                }
            } 8
            Add-Check 'a subfolder opens in Explorer' ($null -ne $explorer)
            Add-Check 'launching an entry closes the stack' ((Wait-StackGone) -and ((Get-LogLines 'stack closed.*entry opened').Count -ge 1))
        }
    }

    if ($explorer) {
        Write-Host '-- deactivation'
        [void][TestNative]::MoveTo($explorer, $work_area.Left + 40, $work_area.Top + 40, 640, 400)
        Start-Sleep -Milliseconds 500
        $stack = Open-Stack 1 'Small Folder'
        if ($stack) {
            $explorerRect = Get-Rect $explorer
            $cx = [int](($explorerRect.Left + $explorerRect.Right) / 2)
            $cy = [int](($explorerRect.Top + $explorerRect.Bottom) / 2) + 60
            if (Invoke-GuardedClick $cx $cy $explorer 'the Explorer window') {
                Add-Check 'clicking another window closes the stack' ((Wait-StackGone) -and ((Get-LogLines 'stack closed.*deactivated').Count -ge 1))
            }
        }
        [void][TestNative]::PostMessageW($explorer, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 500
    }

    Write-Host "-- $Cycles open/close cycles"
    $failures = 0
    for ($warm = 0; $warm -lt 5; $warm++) {
        if (Open-Stack 1 'Small Folder') { [void](Close-ByToggle 1 'Small Folder') }
    }
    Start-Sleep -Seconds 2
    $baseline = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 0
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $point = Get-TilePoint 1
    for ($cycle = 0; $cycle -lt $Cycles; $cycle++) {
        if ([TestNative]::RootWindowAt($point.X, $point.Y) -ne $dock) {
            [void][TestNative]::RaiseWithoutActivating($dock)
            Start-Sleep -Milliseconds 100
            if ([TestNative]::RootWindowAt($point.X, $point.Y) -ne $dock) {
                $failures++
                break
            }
        }
        [TestNative]::Click($point.X, $point.Y)
        if (-not (Wait-Until { Get-Stack } 3)) { $failures++; continue }
        Start-Sleep -Milliseconds 60
        if ([TestNative]::RootWindowAt($point.X, $point.Y) -ne $dock) { $failures++; break }
        [TestNative]::Click($point.X, $point.Y)
        if (-not (Wait-StackGone)) { $failures++ }
    }
    $seconds = [math]::Round($watch.Elapsed.TotalSeconds, 1)
    Add-Check "$Cycles open/close cycles complete" ($failures -eq 0) "failures=$failures seconds=$seconds"
    Start-Sleep -Seconds 3
    $after = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 0
    Add-Check 'GDI and USER counts do not grow' (($after.GdiObjects -le $baseline.GdiObjects) -and ($after.UserObjects -le $baseline.UserObjects)) "gdi=$($baseline.GdiObjects)->$($after.GdiObjects) user=$($baseline.UserObjects)->$($after.UserObjects)"
    Add-Check 'private memory stays flat (within 1 MB)' ($after.PrivateBytesMB - $baseline.PrivateBytesMB -le 1.0) "private_mb=$($baseline.PrivateBytesMB)->$($after.PrivateBytesMB)"
    $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 10
    Add-Check 'idle CPU and wakeups return to zero' ([bool]$idle.IdleOk) "cpu_ms=$($idle.CpuMs) wakeups=$($idle.OtherSwitchesPerSec) input_wakeups=$($idle.InputSwitchesPerSec) cursor_moved=$($idle.CursorMoved) private_mb=$($idle.PrivateBytesMB)"
    Add-Check 'the dock never took the foreground' ([TestNative]::GetForegroundWindow() -ne $dock)
    Add-Check 'no stack window is left behind' (-not (Get-Stack))
    $problems = @(Get-LogLines ' (WARN|ERROR) ' | Where-Object { $_ -notmatch 'stack opened with an error' })
    Add-Check 'no unexpected warnings or errors in the log' ($problems.Count -eq 0) (($problems | Select-Object -First 3) -join ' | ')
}
catch {
    Add-Check 'stack check' $false "$_"
}
finally {
    if ($explorer -and [TestNative]::IsWindow($explorer)) {
        [void][TestNative]::PostMessageW($explorer, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    }
    if ($null -ne $rustdock -and -not $rustdock.HasExited) {
        Stop-Process -Id $rustdock.Id -Force
    }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
