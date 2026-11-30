param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 2,
    [int] $Restarts = 20
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\explorer-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdexplorer.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
. (Join-Path $PSScriptRoot 'TestWindows.ps1')
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$GWL_EXSTYLE = -20
$WS_EX_TOPMOST = 0x8
$RECYCLE_BIN = '::{645FF040-5081-101B-9F08-00AA002F954E}'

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

function Test-Topmost([IntPtr] $Window) {
    ([TestNative]::GetWindowLong($Window, $GWL_EXSTYLE) -band $WS_EX_TOPMOST) -ne 0
}

$line = & $copy --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($line -match 'name="([^"]*)" primary=\w+ dpi=(\d+) bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) work=\S+ id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$target = [pscustomobject]@{
    Name = $Matches[1]; Width = [int]$Matches[3]; Height = [int]$Matches[4]; Left = [int]$Matches[5]; Top = [int]$Matches[6]
    Right = [int]$Matches[5] + [int]$Matches[3]; Bottom = [int]$Matches[6] + [int]$Matches[4]; Id = $Matches[7]
}
Write-Host "== $($target.Name)"

$config = Join-Path $work 'config.json'
@{
    dock  = @{ monitor = @{ device_path = $target.Id; name = $target.Name }; edge = 'bottom' }
    items = @(
        @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
        @{ id = 2; label = 'Recycle Bin'; target = @{ kind = 'shell'; parsing_name = $RECYCLE_BIN } },
        @{ id = 3; label = 'Windows'; target = @{ kind = 'folder'; path = '%SystemRoot%'; open_as = 'stack' } }
    )
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$log = Join-Path $work 'rustdock.log'

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$process = $null
$probe = $null
try {
    $process = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $ready = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'fullscreen detection registered' -Quiet) } 15
    Start-Sleep -Milliseconds 800
    $dock = [TestNative]::FindProcessWindow([uint32]$process.Id, '', 'RustDock')
    $sink = [TestNative]::FindProcessWindow([uint32]$process.Id, 'RustDock.EventSink', '')
    Add-Check 'the dock starts with its event window' ([bool]$ready -and $dock -ne [IntPtr]::Zero -and $sink -ne [IntPtr]::Zero)
    Add-Check 'both fullscreen sources registered at startup' ((Get-Count 'fullscreen detection registered appbar=true shell_hook=true') -eq 1)
    Add-Check 'the Recycle Bin is watched at startup' ((Get-Count 'watching the recycle bin') -eq 1)
    Add-Check 'the tray icon is added at startup' ((Get-Count 'tray icon registered') -eq 1)
    $message = [TestNative]::RegisterWindowMessageW('TaskbarCreated')
    Add-Check 'TaskbarCreated is a registered window message' ($message -ge 0xC000) "id=$message"
    $baseline = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $process.Id -Seconds 0
    $placements = Get-Count 'placement applied'

    Write-Host '-- one shell restart'
    [void][TestNative]::PostMessageW($sink, $message, [IntPtr]::Zero, [IntPtr]::Zero)
    $restarted = Wait-Until { (Get-Count 'the Windows shell restarted') -ge 1 } 4
    Add-Check 'the dock notices the shell restart' ([bool]$restarted)
    Start-Sleep -Milliseconds 600
    Add-Check 'both fullscreen sources are registered again' ((Get-Count 'fullscreen detection registered appbar=true shell_hook=true') -eq 2)
    Add-Check 'the Recycle Bin watch is registered again' ((Get-Count 'watching the recycle bin') -eq 2)
    Add-Check 'the tray icon is added again, once' ((Get-Count 'tray icon registered') -eq 2)
    Add-Check 'the placement is recomputed' ((Get-Count 'placement applied') -gt $placements)
    Add-Check 'the dock window is still there and verified' ([TestNative]::IsWindow($dock) -and (Get-Count 'placement verified') -ge 2)

    Write-Host '-- fullscreen suppression after the restart'
    $entered = Get-Count 'fullscreen=true'
    $probe = Start-FullscreenProbe -Left $target.Left -Top $target.Top -Width $target.Width -Height $target.Height
    if (-not (Wait-Until { [TestNative]::GetForegroundWindow() -eq $probe.Window } 0.5)) {
        $x = $target.Left + [int]($target.Width / 2)
        $y = $target.Top + [int]($target.Height / 2)
        if ([TestNative]::RootWindowAt($x, $y) -eq $probe.Window) { [TestNative]::Click($x, $y) }
    }
    Add-Check 'a fullscreen window still suppresses the dock' ([bool](Wait-Until { (Get-Count 'fullscreen=true') -gt $entered } 4))
    $left = Get-Count 'fullscreen=false'
    Stop-FullscreenProbe $probe
    $probe = $null
    Add-Check 'and releases it' ([bool](Wait-Until { (Get-Count 'fullscreen=false') -gt $left } 4))

    Write-Host "-- $Restarts restarts in a row"
    $before = Get-Count 'the Windows shell restarted'
    for ($round = 1; $round -le $Restarts; $round++) {
        [void][TestNative]::PostMessageW($sink, $message, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 150
    }
    $handled = Wait-Until { (Get-Count 'the Windows shell restarted') -ge $before + $Restarts } 10
    Add-Check 'every restart is handled' ([bool]$handled) "handled=$((Get-Count 'the Windows shell restarted') - $before)"
    Add-Check 'the tray icon is added once per restart' ((Get-Count 'tray icon registered') -eq 2 + $Restarts)
    Start-Sleep -Seconds 2
    $after = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $process.Id -Seconds 0
    Add-Check 'handles, GDI and USER objects stay flat' ($after.Handles -le $baseline.Handles + 4 -and $after.GdiObjects -le $baseline.GdiObjects + 2 -and $after.UserObjects -le $baseline.UserObjects + 2) "handles=$($baseline.Handles)->$($after.Handles) gdi=$($baseline.GdiObjects)->$($after.GdiObjects) user=$($baseline.UserObjects)->$($after.UserObjects)"
    Add-Check 'memory stays flat' ($after.PrivateBytesMB -le $baseline.PrivateBytesMB + 4) "private_mb=$($baseline.PrivateBytesMB)->$($after.PrivateBytesMB)"

    Write-Host '-- the dock still works'
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($dock, [ref] $rect)
    $x = [int](($rect.Left + $rect.Right) / 2)
    $y = [int](($rect.Top + $rect.Bottom) / 2)
    [TestNative]::MovePointer($x, $target.Bottom - 1)
    $raised = Wait-Until { [TestNative]::IsWindowVisible($dock) -and (Test-Topmost $dock) } 3
    Add-Check 'the pointer at the edge raises the dock' ([bool]$raised)
    [TestNative]::MovePointer($target.Left + [int]($target.Width / 2), $target.Top + [int]($target.Height / 3))
    Add-Check 'and leaving lowers it' ([bool](Wait-Until { -not (Test-Topmost $dock) } 3))
    $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $process.Id -Seconds 10
    Add-Check 'idle CPU and wakeups are zero afterwards' ([bool]$idle.IdleOk) "cpu_ms=$($idle.CpuMs) wakeups=$($idle.OtherSwitchesPerSec) input_wakeups=$($idle.InputSwitchesPerSec) cursor_moved=$($idle.CursorMoved)"
    $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
    Add-Check 'no warnings, errors or panics' ($problems.Count -eq 0) (($problems | Select-Object -First 2) -join ' | ')
}
catch {
    Add-Check 'explorer check' $false "$_"
}
finally {
    Stop-FullscreenProbe $probe
    if ($null -ne $process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
