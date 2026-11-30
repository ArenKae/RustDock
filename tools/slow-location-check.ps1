param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0,
    [string] $Dead = '\\192.0.2.1\share'
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\slow-location-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdslow.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$VK_ESCAPE = 0x1B
$TILE_PADDING = 2
$DOCK_PADDING = 8
$SPACING = 8
$ICON = 48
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
        Start-Sleep -Milliseconds 20
    }
    $null
}

function Get-LogLines([string] $Pattern) {
    @(Select-String -Path $log -Pattern $Pattern | ForEach-Object Line)
}

function Get-Stack {
    $window = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', $STACK_TITLE)
    if ($window -ne [IntPtr]::Zero -and [TestNative]::IsWindowVisible($window)) { $window } else { $null }
}

function Get-TilePoint([int] $Index) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($dock, [ref] $rect)
    $x = $rect.Left + [int][math]::Round($scale * ($DOCK_PADDING + $Index * ($ICON + 2 * $TILE_PADDING + $SPACING) + $TILE_PADDING + $ICON / 2))
    [pscustomobject]@{ X = $x; Y = [int](($rect.Top + $rect.Bottom) / 2) }
}

function Open-DeadStack {
    [void][TestNative]::RaiseWithoutActivating($dock)
    Start-Sleep -Milliseconds 150
    $point = Get-TilePoint 2
    if ([TestNative]::RootWindowAt($point.X, $point.Y) -ne $dock) {
        Add-Check 'the dead-folder tile is under the click point' $false 'click skipped'
        return $null
    }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    [TestNative]::Click($point.X, $point.Y)
    $stack = Wait-Until { Get-Stack } 8
    [pscustomobject]@{ Window = $stack; Milliseconds = [int]$watch.ElapsedMilliseconds }
}

$line = & $copy --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($line -match 'name="([^"]*)" primary=\w+ dpi=(\d+) .* id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$scale = [int]$Matches[2] / 96
$monitorId = $Matches[3]
Write-Host "== $monitorName, dead location $Dead"

$config = Join-Path $work 'config.json'
@{
    log_level = 'info'
    dock      = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom' }
    items     = @(
        @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
        @{ id = 2; label = 'Dead program'; target = @{ kind = 'executable'; path = "$Dead\tool.exe" } },
        @{ id = 3; label = 'Dead folder'; target = @{ kind = 'folder'; path = "$Dead\Documents"; open_as = 'stack' } },
        @{ id = 4; label = 'Dead file'; target = @{ kind = 'file'; path = "$Dead\notes.txt" } }
    )
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$log = Join-Path $work 'rustdock.log'

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$rustdock = $null
try {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $rustdock = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 60
    $startupMs = [int]$watch.ElapsedMilliseconds
    Add-Check 'a dock holding items on a dead share starts without waiting for it' ([bool]$verified -and $startupMs -lt 5000) "ready_after_ms=$startupMs"
    Start-Sleep -Milliseconds 800
    $dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
    $sink = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, 'RustDock.EventSink', '')
    Add-Check 'the dock window is placed and the UI answers' ($dock -ne [IntPtr]::Zero -and [TestNative]::SendWithTimeout($sink, 0, 0, 0, 1000) -ge 0)
    Add-Check 'startup logs no warnings or errors' ((Get-LogLines ' (WARN|ERROR) ').Count -eq 0) ((Get-LogLines ' (WARN|ERROR) ' | Select-Object -First 2) -join ' | ')

    Write-Host '-- opening a stack on the dead share'
    $first = Open-DeadStack
    if ($first -and $first.Window) {
        Add-Check 'the stack opens within the listing budget' ($first.Milliseconds -lt 5500) "after_ms=$($first.Milliseconds)"
        $failed = @(Get-LogLines 'stack opened with an error')
        Add-Check 'it says the location is not responding' ($failed.Count -eq 1 -and $failed[0] -match 'This location is not responding') (($failed | Select-Object -First 1))
        Add-Check 'the dock process is still running' (-not $rustdock.HasExited)
        if ([TestNative]::GetForegroundWindow() -eq $first.Window) {
            [TestNative]::TypeKey($VK_ESCAPE)
        }
        Add-Check 'Esc closes the message' ([bool](Wait-Until { -not (Get-Stack) } 3))
        Start-Sleep -Milliseconds 700

        $second = Open-DeadStack
        Add-Check 'a second open on the same dead share answers at once' ($second -and $second.Window -and $second.Milliseconds -lt 1500) "after_ms=$(if ($second) { $second.Milliseconds })"
        if ($second -and $second.Window -and [TestNative]::GetForegroundWindow() -eq $second.Window) {
            [TestNative]::TypeKey($VK_ESCAPE)
        }
        [void](Wait-Until { -not (Get-Stack) } 3)
    }
    else {
        Add-Check 'the stack on the dead share opens' $false
    }

    Write-Host '-- clicking a dead program and a dead file'
    $launches = 0
    foreach ($index in 1, 3) {
        [void][TestNative]::RaiseWithoutActivating($dock)
        Start-Sleep -Milliseconds 150
        $point = Get-TilePoint $index
        if ([TestNative]::RootWindowAt($point.X, $point.Y) -eq $dock) {
            [TestNative]::Click($point.X, $point.Y)
            $launches++
            Start-Sleep -Milliseconds 400
        }
    }
    $answered = [TestNative]::SendWithTimeout($sink, 0, 0, 0, 3000) -ge 0
    Add-Check 'the UI keeps answering while the Shell works on dead launches' ($launches -eq 2 -and $answered) "clicked=$launches"
    $deadline = (Get-Date).AddSeconds(45)
    while ((Get-Date) -lt $deadline) {
        $dialog = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '#32770', '')
        if ($dialog -ne [IntPtr]::Zero) {
            [void][TestNative]::PostMessageW($dialog, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
            Start-Sleep -Milliseconds 300
        }
        elseif ((Get-LogLines 'launch failed').Count -ge 2) {
            break
        }
        Start-Sleep -Milliseconds 300
    }
    Add-Check 'both dead launches end with a logged failure, not a hang' ((Get-LogLines 'launch failed').Count -ge 2) "failures=$((Get-LogLines 'launch failed').Count)"

    Write-Host '-- afterwards'
    Start-Sleep -Seconds 5
    $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 15
    Add-Check 'the dock is idle again' ([bool]$idle.IdleOk) "cpu_ms=$($idle.CpuMs) wakeups=$($idle.OtherSwitchesPerSec) input_wakeups=$($idle.InputSwitchesPerSec) cursor_moved=$($idle.CursorMoved) threads=$($idle.Threads) private_mb=$($idle.PrivateBytesMB) busy=[$($idle.BusyThreads)]"
    Add-Check 'no panics were logged' ((Get-LogLines 'panicked').Count -eq 0)
}
catch {
    Add-Check 'slow location check' $false "$_"
}
finally {
    if ($null -ne $rustdock -and -not $rustdock.HasExited) {
        Stop-Process -Id $rustdock.Id -Force
    }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
