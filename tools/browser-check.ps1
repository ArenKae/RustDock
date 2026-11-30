param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 2,
    [string] $Browser = (Join-Path ${env:ProgramFiles(x86)} 'Microsoft\Edge\Application\msedge.exe')
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\browser-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdbrowser.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy
if (-not (Test-Path $Browser)) {
    throw "browser not found: $Browser"
}

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$VK_ESCAPE = 0x1B
$VK_F11 = 0x7A
$WM_CLOSE = 0x0010
$PAGE_TITLE = 'RustDock fullscreen page'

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

function Get-Rect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    $rect
}

function Find-PageWindow {
    foreach ($window in [TestNative]::VisibleWindows()) {
        if ([TestNative]::ClassOf($window) -eq 'Chrome_WidgetWin_1' -and [TestNative]::TitleOf($window).StartsWith($PAGE_TITLE)) {
            return $window
        }
    }
}

function Stop-BrowserProcesses {
    Get-CimInstance Win32_Process -Filter "Name = 'msedge.exe'" -ErrorAction SilentlyContinue |
        Where-Object { $_.CommandLine -and $_.CommandLine.Contains($profile) } |
        ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
}

function Invoke-Scenario {
    $script:dockProcess = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $ready = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'fullscreen detection registered' -Quiet) } 15
    Add-Check 'the dock starts' ([bool]$ready)

    $arguments = @(
        "--user-data-dir=`"$profile`"", '--no-first-run', '--no-default-browser-check', '--disable-extensions', '--disable-sync',
        '--disable-features=msEdgeSidebar,Translate', "--window-position=$($target.Left + 60),$($target.Top + 60)", '--window-size=800,600',
        '--new-window', "`"file:///$($page -replace '\\', '/')`""
    ) -join ' '
    Start-Process -FilePath $Browser -ArgumentList $arguments | Out-Null
    $script:window = Wait-Until { $found = Find-PageWindow; if ($found) { $found } } 20
    if (-not $script:window) {
        Add-Check 'the browser window appears' $false
        return
    }
    $rect = Get-Rect $script:window
    $centerX = [int](($rect.Left + $rect.Right) / 2)
    $centerY = [int](($rect.Top + $rect.Bottom) / 2)
    $onTarget = $centerX -ge $target.Left -and $centerX -lt $target.Right -and $centerY -ge $target.Top -and $centerY -lt $target.Bottom
    Add-Check 'the browser window opens on the test monitor' $onTarget "rect=$($rect.Left),$($rect.Top)-$($rect.Right),$($rect.Bottom)"
    if (-not $onTarget) {
        return
    }
    Start-Sleep -Seconds 1
    if ([TestNative]::RootWindowAt($centerX, $centerY) -ne $script:window) {
        Add-Check 'the browser page is under the click point' $false 'click skipped'
        return
    }
    [TestNative]::Click($centerX, $centerY)

    Write-Host '-- page fullscreen (a video player or game in the page)'
    $entered = Wait-Until { (Get-Count 'fullscreen=true') -ge 1 } 5
    Add-Check 'the dock notices the page going fullscreen' ([bool]$entered)
    $fullscreen = Get-Rect $script:window
    Add-Check 'the browser covers the whole monitor' ($fullscreen.Left -le $target.Left -and $fullscreen.Top -le $target.Top -and $fullscreen.Right -ge $target.Right -and $fullscreen.Bottom -ge $target.Bottom) "rect=$($fullscreen.Left),$($fullscreen.Top)-$($fullscreen.Right),$($fullscreen.Bottom)"
    $edgeX = [int](($target.Left + $target.Right) / 2)
    [TestNative]::MovePointer($edgeX, $target.Bottom - 1)
    Start-Sleep -Milliseconds 700
    $dock = [TestNative]::FindProcessWindow([uint32]$script:dockProcess.Id, '', 'RustDock')
    Add-Check 'the pointer at the edge does not bring the dock over it' ([TestNative]::RootWindowAt($edgeX, $target.Bottom - 20) -ne $dock)
    [TestNative]::MovePointer($centerX, $centerY)
    [TestNative]::TypeKey($VK_ESCAPE)
    Add-Check 'Esc ends it and the dock is released' ([bool](Wait-Until { (Get-Count 'fullscreen=false') -ge 1 } 5))

    Write-Host '-- F11'
    Start-Sleep -Milliseconds 800
    $rect = Get-Rect $script:window
    $inside = [pscustomobject]@{ X = [int](($rect.Left + $rect.Right) / 2); Y = [int](($rect.Top + $rect.Bottom) / 2) }
    if ([TestNative]::RootWindowAt($inside.X, $inside.Y) -eq $script:window) {
        [TestNative]::Click($inside.X, $inside.Y)
        Start-Sleep -Milliseconds 300
    }
    $before = Get-Count 'fullscreen=true'
    [TestNative]::TypeKey($VK_F11)
    Add-Check 'F11 browser fullscreen suppresses the dock' ([bool](Wait-Until { (Get-Count 'fullscreen=true') -gt $before } 5))
    $leaves = Get-Count 'fullscreen=false'
    [TestNative]::TypeKey($VK_F11)
    Add-Check 'F11 again releases it' ([bool](Wait-Until { (Get-Count 'fullscreen=false') -gt $leaves } 5))

    $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' | ForEach-Object Line)
    Add-Check 'the dock logged no warnings, errors or panics' ($problems.Count -eq 0) (($problems | Select-Object -First 2) -join ' | ')
    Add-Check 'the dock is still running' (-not $script:dockProcess.HasExited)
}

$line = & $copy --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($line -match 'name="([^"]*)" primary=\w+ dpi=\d+ bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) .* id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$target = [pscustomobject]@{
    Name = $Matches[1]; Width = [int]$Matches[2]; Height = [int]$Matches[3]; Left = [int]$Matches[4]; Top = [int]$Matches[5]
    Right = [int]$Matches[4] + [int]$Matches[2]; Bottom = [int]$Matches[5] + [int]$Matches[3]; Id = $Matches[6]
}
Write-Host "== $($target.Name), $(Split-Path $Browser -Leaf)"

$profile = Join-Path $work 'profile'
$page = Join-Path $work 'page.html'
Set-Content -LiteralPath $page -Value "<!doctype html><html><head><title>$PAGE_TITLE</title></head><body style='margin:0'><button style='width:100%;height:100vh;font-size:32px;border:0' onclick='document.documentElement.requestFullscreen()'>Click for page fullscreen</button></body></html>"
$config = Join-Path $work 'config.json'
@{
    dock  = @{ monitor = @{ device_path = $target.Id; name = $target.Name }; edge = 'bottom' }
    items = @(1..3 | ForEach-Object { @{ id = $_; label = "Item $_"; target = @{ kind = 'executable'; path = '%SystemRoot%\notepad.exe' } } })
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
$log = Join-Path $work 'rustdock.log'

$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)
$dockProcess = $null
$window = [IntPtr]::Zero
try {
    Invoke-Scenario
}
catch {
    Add-Check 'browser check' $false "$_"
}
finally {
    if ($window -and $window -ne [IntPtr]::Zero -and [TestNative]::IsWindow($window)) {
        [void][TestNative]::PostMessageW($window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        Start-Sleep -Milliseconds 800
    }
    Stop-BrowserProcesses
    if ($null -ne $dockProcess -and -not $dockProcess.HasExited) { Stop-Process -Id $dockProcess.Id -Force }
    [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
