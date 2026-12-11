param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [string] $MonitorList = '0',
    [int] $IdleSeconds = 20,
    [switch] $NoClicks
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\icon-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName Microsoft.VisualBasic
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_CLOSE = 0x0010
$TILE_PADDING = 2
$DOCK_PADDING = 8
$SPACING = 8
$ICON = 48
$BIN_INDEX = 4
$PANEL_INDEX = 5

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

function Get-LogCount([string] $Log, [string] $Text) {
    @(Select-String -Path $Log -SimpleMatch $Text).Count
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
    $Path
}

function Get-TileDifference([string] $First, [string] $Second, $Tile) {
    $a = [System.Drawing.Bitmap]::FromFile($First)
    $b = [System.Drawing.Bitmap]::FromFile($Second)
    try {
        $changed = 0
        for ($x = $Tile.X; $x -lt $Tile.X + $Tile.Size; $x++) {
            for ($y = $Tile.Y; $y -lt $Tile.Y + $Tile.Size; $y++) {
                if ($a.GetPixel($x, $y) -ne $b.GetPixel($x, $y)) {
                    $changed++
                }
            }
        }
        $changed
    }
    finally {
        $a.Dispose()
        $b.Dispose()
    }
}

function Close-Window($Window) {
    if ($null -ne $Window -and $Window -ne [IntPtr]::Zero -and [TestNative]::IsWindow($Window)) {
        [void][TestNative]::PostMessageW($Window, $WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    }
}

function New-TestAssets {
    $png = Join-Path $work 'custom.png'
    $bitmap = [System.Drawing.Bitmap]::new(96, 96)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.Clear([System.Drawing.Color]::Transparent)
    $graphics.FillEllipse([System.Drawing.Brushes]::OrangeRed, 8, 8, 80, 80)
    $graphics.FillRectangle([System.Drawing.Brushes]::White, 38, 20, 20, 56)
    $graphics.Dispose()
    $bitmap.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)

    $ico = Join-Path $work 'custom.ico'
    $small = [System.Drawing.Bitmap]::new(64, 64)
    $paint = [System.Drawing.Graphics]::FromImage($small)
    $paint.Clear([System.Drawing.Color]::Transparent)
    $paint.FillRectangle([System.Drawing.Brushes]::SeaGreen, 4, 4, 56, 56)
    $paint.FillEllipse([System.Drawing.Brushes]::Gold, 18, 18, 28, 28)
    $paint.Dispose()
    $icon = [System.Drawing.Icon]::FromHandle($small.GetHicon())
    $stream = [System.IO.File]::Create($ico)
    $icon.Save($stream)
    $stream.Dispose()
    $bitmap.Dispose()
    $small.Dispose()

    Set-Content -LiteralPath (Join-Path $work 'hello.txt') -Value 'icon check'
    Set-Content -LiteralPath (Join-Path $work 'second.txt') -Value 'icon check'
    New-Item -ItemType Directory -Force -Path (Join-Path $work 'Sample Folder') | Out-Null
    [pscustomobject]@{ Png = $png; Ico = $ico }
}

function Get-RecycleBinCount {
    @((New-Object -ComObject Shell.Application).NameSpace(10).Items()).Count
}

$Monitors = @($MonitorList -split ',' | ForEach-Object { [int]$_ })
$assets = New-TestAssets
$cursor = [TestNative+POINT]::new()
[void][TestNative]::GetCursorPos([ref] $cursor)

foreach ($monitorIndex in $Monitors) {
    $full = $monitorIndex -eq $Monitors[0]
    $monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${monitorIndex}: " }
    if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=(\d+) .* id=(.+)$')) {
        throw "monitor index $monitorIndex not found"
    }
    $monitorName = $Matches[1]
    $scale = [int]$Matches[2] / 96
    $monitorId = $Matches[3]
    Write-Host "== $monitorName at $([int]($scale * 100))%"

    $items = @(
        @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
        @{ id = 2; label = 'Hello'; target = @{ kind = 'file'; path = (Join-Path $work 'hello.txt') } },
        @{ id = 3; label = 'Second'; target = @{ kind = 'file'; path = (Join-Path $work 'second.txt') } },
        @{ id = 4; label = 'Folder'; target = @{ kind = 'folder'; path = (Join-Path $work 'Sample Folder'); open_as = 'explorer' } },
        @{ id = 5; label = 'Recycle Bin'; target = @{ kind = 'shell'; parsing_name = '::{645FF040-5081-101B-9F08-00AA002F954E}' } },
        @{ id = 6; label = 'Control Panel'; target = @{ kind = 'shell'; parsing_name = '::{26EE0668-A00A-44D7-9371-BEB064C98683}' } },
        @{ id = 7; label = 'Missing App'; target = @{ kind = 'executable'; path = 'C:\RustDock-missing\nothing.exe' } },
        @{ id = 8; label = 'Custom Png'; target = @{ kind = 'file'; path = (Join-Path $work 'hello.txt') }; icon = @{ kind = 'custom'; path = $assets.Png } },
        @{ id = 9; label = 'Custom Ico'; target = @{ kind = 'folder'; path = (Join-Path $work 'Sample Folder'); open_as = 'explorer' }; icon = @{ kind = 'custom'; path = $assets.Ico } }
    )
    $config = Join-Path $work "config-$monitorIndex.json"
    @{ log_level = 'debug'; dock = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom' }; items = $items } |
        ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
    $log = Join-Path $work "rustdock-$monitorIndex.log"
    $rustdock = $null
    try {
        $rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
            -RedirectStandardOutput $log -RedirectStandardError "$log.err"
        $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 15
        Start-Sleep -Seconds 2
        $dock = [TestNative]::FindProcessWindow([uint32]$rustdock.Id, '', 'RustDock')
        Add-Check 'starts and verifies its placement' ([bool]$verified)

        $extracted = Get-LogCount $log 'icon extracted'
        $startupRefreshes = Get-LogCount $log 'recycle bin changed'
        Add-Check 'one extraction per distinct icon (7 keys for 9 items, the missing target needs none)' ($extracted -eq (7 + $startupRefreshes)) "extracted=$extracted bin_notifications=$startupRefreshes"
        Add-Check 'no icon request failed' ((Get-LogCount $log 'icon unavailable') -eq 0) "unavailable=$(Get-LogCount $log 'icon unavailable')"

        [void][TestNative]::RaiseWithoutActivating($dock)
        Start-Sleep -Milliseconds 300
        $dockRect = Get-Rect $dock
        $shot = Save-Region $dockRect (Join-Path $work "dock-$monitorIndex.png")
        Write-Host "    screenshot: $shot"

        $before = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 0
        $sample = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds $IdleSeconds
        $after = Get-LogCount $log 'icon extracted'
        Add-Check "no extraction while idle ($IdleSeconds s)" ($after -eq $extracted) "extracted=$after"
        Add-Check 'GDI and USER object counts stay flat while idle' (($sample.GdiObjects -eq $before.GdiObjects) -and ($sample.UserObjects -eq $before.UserObjects)) "gdi=$($before.GdiObjects)->$($sample.GdiObjects) user=$($before.UserObjects)->$($sample.UserObjects)"
        Add-Check 'idle CPU and wakeups stay at zero' ([bool]$sample.IdleOk) "cpu_ms=$($sample.CpuMs) wakeups=$($sample.OtherSwitchesPerSec) input_wakeups=$($sample.InputSwitchesPerSec) cursor_moved=$($sample.CursorMoved) private_mb=$($sample.PrivateBytesMB)"

        if (-not $full -or $NoClicks) {
            continue
        }

        $physical = [int][math]::Round($scale * $ICON)
        $step = [int][math]::Round($scale * ($ICON + 2 * $TILE_PADDING + $SPACING))
        $binTile = [pscustomobject]@{
            X    = [int][math]::Round($scale * $DOCK_PADDING) + $BIN_INDEX * $step + [int][math]::Round($scale * $TILE_PADDING)
            Y    = [int][math]::Round($scale * ($DOCK_PADDING + $TILE_PADDING))
            Size = $physical
        }
        $centerY = [int](($dockRect.Top + $dockRect.Bottom) / 2)
        foreach ($case in @(@{ Name = 'Recycle Bin'; Index = $BIN_INDEX; Title = '*Recycle Bin*' }, @{ Name = 'Control Panel'; Index = $PANEL_INDEX; Title = '*Control Panel*' })) {
            $x = $dockRect.Left + [int][math]::Round($scale * ($DOCK_PADDING + $case.Index * ($ICON + 2 * $TILE_PADDING + $SPACING) + $TILE_PADDING + $ICON / 2))
            [void][TestNative]::RaiseWithoutActivating($dock)
            Start-Sleep -Milliseconds 200
            if ([TestNative]::RootWindowAt($x, $centerY) -ne $dock) {
                Add-Check "$($case.Name) tile is under the click point" $false 'click skipped'
                continue
            }
            $existing = [TestNative]::VisibleWindows()
            [TestNative]::Click($x, $centerY)
            $window = Wait-Until {
                foreach ($candidate in [TestNative]::VisibleWindows()) {
                    if ($existing -notcontains $candidate -and [TestNative]::TitleOf($candidate) -like $case.Title) { return $candidate }
                }
            } 8
            Add-Check "$($case.Name) opens its Shell window" ($null -ne $window) ("title='{0}'" -f $(if ($window) { [TestNative]::TitleOf($window) } else { '' }))
            $released = Wait-Until { [TestNative]::GetForegroundWindow() -ne $dock } 6
            Add-Check "the dock does not keep the foreground ($($case.Name))" ([bool]$released)
            Close-Window $window
            Start-Sleep -Milliseconds 700
        }

        $initialCount = Get-RecycleBinCount
        Write-Host "    recycle bin items at start: $initialCount"
        [void][TestNative]::RaiseWithoutActivating($dock)
        Start-Sleep -Milliseconds 300
        $emptyOrFull = Save-Region (Get-Rect $dock) (Join-Path $work 'bin-before.png')

        $events = Get-LogCount $log 'recycle bin changed'
        $temporary = Join-Path $work 'recycle-me.txt'
        Set-Content -LiteralPath $temporary -Value 'temporary'
        [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($temporary, 'OnlyErrorDialogs', 'SendToRecycleBin')
        $notified = Wait-Until { (Get-LogCount $log 'recycle bin changed') -gt $events } 10
        if ($initialCount -eq 0) {
            Add-Check 'recycling a file notifies the dock' ([bool]$notified) "events=$(Get-LogCount $log 'recycle bin changed')"
        }
        else {
            Write-Host "    recycling into an already-full bin raised no event (notified=$([bool]$notified)); only state changes do"
        }
        Start-Sleep -Seconds 1
        [void][TestNative]::RaiseWithoutActivating($dock)
        Start-Sleep -Milliseconds 300
        $afterRecycle = Save-Region (Get-Rect $dock) (Join-Path $work 'bin-after-recycle.png')
        $changed = Get-TileDifference $emptyOrFull $afterRecycle $binTile
        if ($initialCount -eq 0) {
            Add-Check 'the Recycle Bin icon switches from empty to full' ($changed -gt 20) "changed_pixels=$changed"
        }
        else {
            Write-Host "    bin was not empty, so the empty/full switch is not observable (changed_pixels=$changed)"
        }

        $events = Get-LogCount $log 'recycle bin changed'
        $restored = $false
        foreach ($entry in (New-Object -ComObject Shell.Application).NameSpace(10).Items()) {
            if ($entry.Name -like 'recycle-me*') {
                $entry.InvokeVerb('undelete')
                $restored = $true
            }
        }
        $back = Wait-Until { Test-Path -LiteralPath $temporary } 10
        Add-Check 'the temporary file was restored out of the bin' ($restored -and [bool]$back)
        $notified = Wait-Until { (Get-LogCount $log 'recycle bin changed') -gt $events } 10
        Add-Check 'restoring it notifies the dock too' ([bool]$notified)
        if ($initialCount -eq 0) {
            Start-Sleep -Seconds 1
            [void][TestNative]::RaiseWithoutActivating($dock)
            Start-Sleep -Milliseconds 300
            $afterRestore = Save-Region (Get-Rect $dock) (Join-Path $work 'bin-after-restore.png')
            $back = Get-TileDifference $emptyOrFull $afterRestore $binTile
            Add-Check 'the Recycle Bin icon returns to empty' ($back -le 20) "changed_pixels=$back"
        }
        $refreshes = Get-LogCount $log 'recycle bin changed'
        Add-Check 'extractions grow only by one per recycle bin notification' ((Get-LogCount $log 'icon extracted') -eq ($extracted + $refreshes)) "extracted=$(Get-LogCount $log 'icon extracted') notifications=$refreshes"
    }
    catch {
        Add-Check 'icon check' $false "$_"
    }
    finally {
        if ($null -ne $rustdock -and -not $rustdock.HasExited) {
            Stop-Process -Id $rustdock.Id -Force
        }
        [void][TestNative]::SetCursorPos($cursor.X, $cursor.Y)
    }
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
