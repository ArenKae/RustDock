param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0,
    [int] $Other = 2
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\lower-check'
New-Item -ItemType Directory -Force -Path $work | Out-Null
if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
. (Join-Path $PSScriptRoot 'TestWindows.ps1')
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
$copy = Join-Path $work 'rdlower.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy -Force

$GWL_EXSTYLE = -20
$WS_EX_TOPMOST = 0x8
$WM_CLOSE = 0x0010

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  {0}: {1} {2}" -f $result, $Name, $Detail)
}

function Wait-Until([scriptblock] $Condition, [double] $Seconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $Seconds) {
        $value = & $Condition
        if ($value) { return $value }
        Start-Sleep -Milliseconds 50
    }
    $null
}

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Get-MonitorInfo([int] $Index) {
    $line = & $copy --list-monitors | Where-Object { $_ -match "^${Index}: " }
    if (-not ($line -match 'bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$')) {
        throw "monitor index $Index not found"
    }
    [pscustomobject]@{
        Width = [int]$Matches[1]; Height = [int]$Matches[2]; Left = [int]$Matches[3]; Top = [int]$Matches[4]
        WorkLeft = [int]$Matches[7]; WorkTop = [int]$Matches[8]; Id = $Matches[9]
    }
}

function Test-Topmost([IntPtr] $Window) {
    ([TestNative]::GetWindowLong($Window, $GWL_EXSTYLE) -band $WS_EX_TOPMOST) -ne 0
}

$target = Get-MonitorInfo $Monitor
$away = Get-MonitorInfo $Other
$config = Join-Path $work 'config.json'
@{ dock = @{ monitor = @{ device_path = $target.Id }; edge = 'bottom' }
   items = @(@{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } }) } |
    ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$rustdock = $null
$editors = @()
try {
    $rustdock = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput (Join-Path $work 'out.log') -RedirectStandardError (Join-Path $work 'err.log')
    $dock = Wait-Until { $w = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock'); if ($w -ne [IntPtr]::Zero) { $w } } 15
    Start-Sleep -Milliseconds 1500

    $near = Start-HiddenNotepad -Left ($target.WorkLeft + 100) -Top ($target.WorkTop + 100) -Maximize
    $editors += $near
    Start-Sleep -Milliseconds 500
    $far = Start-HiddenNotepad -Left ($away.WorkLeft + 100) -Top ($away.WorkTop + 100)
    $editors += $far
    Start-Sleep -Milliseconds 700
    $nearWindow = $near.Window
    $farWindow = $far.Window
    $farRect = Get-Rect $farWindow
    $farX = [int](($farRect.Left + $farRect.Right) / 2)
    $farY = [int](($farRect.Top + $farRect.Bottom) / 2)
    if ([TestNative]::RootWindowAt($farX, $farY) -eq $farWindow) {
        [TestNative]::Click($farX, $farY)
        Start-Sleep -Milliseconds 400
    }
    Add-Check 'the focused window is on the other monitor' ([TestNative]::GetForegroundWindow() -eq $farWindow)

    $rect = Get-Rect $dock
    $x = [int](($rect.Left + $rect.Right) / 2)
    $y = [int](($rect.Top + $rect.Bottom) / 2)
    [TestNative]::MovePointer($x, $target.Top + $target.Height - 1)
    $raised = Wait-Until { Test-Topmost $dock } 3
    Add-Check 'the trigger raises the dock over the maximized window' ([bool]$raised -and [TestNative]::RootWindowAt($x, $y) -eq $dock)

    [TestNative]::MovePointer($away.Left + [int]($away.Width / 2), $away.Top + [int]($away.Height / 2))
    Start-Sleep -Milliseconds 900
    $under = [TestNative]::RootWindowAt($x, $y)
    Add-Check 'leaving the trigger lowers the dock behind the maximized window' ((-not (Test-Topmost $dock)) -and $under -eq $nearWindow) ("topmost={0} z_dock={1} z_near={2}" -f (Test-Topmost $dock), [TestNative]::ZIndex($dock), [TestNative]::ZIndex($nearWindow))
}
catch {
    Add-Check 'lower check' $false "$_"
}
finally {
    foreach ($editor in $editors) {
        if ($editor -and -not $editor.Process.HasExited) {
            [void][TestNative]::PostMessageW($editor.Window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        }
    }
    Start-Sleep -Milliseconds 500
    foreach ($editor in $editors) {
        if ($editor -and -not $editor.Process.HasExited) { Stop-Process -Id $editor.Process.Id -Force -ErrorAction SilentlyContinue }
    }
    if ($null -ne $rustdock -and -not $rustdock.HasExited) { Stop-Process -Id $rustdock.Id -Force }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
