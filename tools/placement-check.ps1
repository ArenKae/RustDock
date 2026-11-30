param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [string] $MonitorList = '0,2',
    [switch] $IncludePrimary,
    [switch] $Topology,
    [int] $TopologyMonitor = -1
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\placement-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$ITEM_COUNT = 6
$TILE_PADDING = 2
$DOCK_PADDING = 8
$defaults = @{
    edge = 'bottom'; alignment = 'center'; offset = 0; margin = 0; icon_size = 48; spacing = 8
    use_work_area = $true; trigger_thickness = 2
}

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  {0}: {1} {2}" -f $result, $Name, $Detail)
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

function Format-Rect($Rect) {
    "{0}x{1}@{2},{3}" -f ($Rect.Right - $Rect.Left), ($Rect.Bottom - $Rect.Top), $Rect.Left, $Rect.Top
}

function Get-WindowRect([IntPtr] $Window) {
    $rect = [TestNative+RECT]::new()
    [void][TestNative]::GetWindowRect($Window, [ref] $rect)
    [pscustomobject]@{ Left = $rect.Left; Top = $rect.Top; Right = $rect.Right; Bottom = $rect.Bottom }
}

function Get-Monitors {
    $pattern = '^(\d+): (\S+) name="([^"]*)" primary=(\w+) dpi=(\d+) bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) work=(\d+)x(\d+)@(-?\d+),(-?\d+) id=(.+)$'
    foreach ($line in @(& $Exe --list-monitors | Out-String -Stream)) {
        if ($line -match $pattern) {
            [pscustomobject]@{
                Index   = [int]$Matches[1]
                Device  = $Matches[2]
                Name    = $Matches[3]
                Primary = $Matches[4] -eq 'true'
                Dpi     = [int]$Matches[5]
                Bounds  = [pscustomobject]@{ Left = [int]$Matches[8]; Top = [int]$Matches[9]; Right = [int]$Matches[8] + [int]$Matches[6]; Bottom = [int]$Matches[9] + [int]$Matches[7] }
                Work    = [pscustomobject]@{ Left = [int]$Matches[12]; Top = [int]$Matches[13]; Right = [int]$Matches[12] + [int]$Matches[10]; Bottom = [int]$Matches[13] + [int]$Matches[11] }
                Id      = $Matches[14]
            }
        }
    }
}

function ConvertTo-Physical([double] $Logical, [double] $Scale) {
    [int][math]::Round($Logical * $Scale, [MidpointRounding]::AwayFromZero)
}

function Get-ExpectedLayout($Monitor, [hashtable] $Dock) {
    $settings = $defaults.Clone()
    foreach ($key in $Dock.Keys) {
        $settings[$key] = $Dock[$key]
    }
    $scale = $Monitor.Dpi / 96
    $area = if ($settings.use_work_area) { $Monitor.Work } else { $Monitor.Bounds }
    $tile = $settings.icon_size + 2 * $TILE_PADDING
    $horizontal = $settings.edge -in 'bottom', 'top'
    $spanStart = if ($horizontal) { $area.Left } else { $area.Top }
    $spanEnd = if ($horizontal) { $area.Right } else { $area.Bottom }
    $logicalLength = $ITEM_COUNT * $tile + ($ITEM_COUNT - 1) * $settings.spacing + 2 * $DOCK_PADDING
    $length = [math]::Min((ConvertTo-Physical $logicalLength $scale), $spanEnd - $spanStart)
    $depthSpan = if ($horizontal) { $area.Bottom - $area.Top } else { $area.Right - $area.Left }
    $thickness = [math]::Min((ConvertTo-Physical ($tile + 2 * $DOCK_PADDING) $scale), $depthSpan)
    $margin = [math]::Max(0, [math]::Min((ConvertTo-Physical $settings.margin $scale), $depthSpan - $thickness))
    $offset = ConvertTo-Physical $settings.offset $scale
    $screen = $Monitor.Bounds
    $reachCap = if ($horizontal) { [int][math]::Truncate(($screen.Bottom - $screen.Top) / 2) } else { [int][math]::Truncate(($screen.Right - $screen.Left) / 2) }
    $reach = [math]::Min($settings.trigger_thickness, $reachCap)
    $along = switch ($settings.alignment) {
        'start' { $spanStart + $offset }
        'center' { $spanStart + [int][math]::Truncate(($spanEnd - $spanStart - $length) / 2) + $offset }
        'end' { $spanEnd - $length - $offset }
    }
    $along = [math]::Max($spanStart, [math]::Min($along, $spanEnd - $length))
    switch ($settings.edge) {
        'bottom' {
            $dockArea = @{ Left = $along; Top = $area.Bottom - $margin - $thickness; Right = $along + $length; Bottom = $area.Bottom - $margin }
            $depth = [math]::Max(1, [math]::Max($screen.Bottom - $dockArea.Bottom, $reach))
            $triggerArea = @{ Left = $along; Top = $screen.Bottom - $depth; Right = $along + $length; Bottom = $screen.Bottom }
        }
        'top' {
            $dockArea = @{ Left = $along; Top = $area.Top + $margin; Right = $along + $length; Bottom = $area.Top + $margin + $thickness }
            $depth = [math]::Max(1, [math]::Max($dockArea.Top - $screen.Top, $reach))
            $triggerArea = @{ Left = $along; Top = $screen.Top; Right = $along + $length; Bottom = $screen.Top + $depth }
        }
        'left' {
            $dockArea = @{ Left = $area.Left + $margin; Top = $along; Right = $area.Left + $margin + $thickness; Bottom = $along + $length }
            $depth = [math]::Max(1, [math]::Max($dockArea.Left - $screen.Left, $reach))
            $triggerArea = @{ Left = $screen.Left; Top = $along; Right = $screen.Left + $depth; Bottom = $along + $length }
        }
        'right' {
            $dockArea = @{ Left = $area.Right - $margin - $thickness; Top = $along; Right = $area.Right - $margin; Bottom = $along + $length }
            $depth = [math]::Max(1, [math]::Max($screen.Right - $dockArea.Right, $reach))
            $triggerArea = @{ Left = $screen.Right - $depth; Top = $along; Right = $screen.Right; Bottom = $along + $length }
        }
    }
    [pscustomobject]@{ Dock = [pscustomobject]$dockArea; Trigger = [pscustomobject]$triggerArea }
}

function Test-SameRect($Actual, $Expected) {
    ($Actual.Left -eq $Expected.Left) -and ($Actual.Top -eq $Expected.Top) -and
    ($Actual.Right -eq $Expected.Right) -and ($Actual.Bottom -eq $Expected.Bottom)
}

function New-Config([string] $Name, [hashtable] $Dock) {
    $items = foreach ($id in 1..$ITEM_COUNT) {
        @{ id = $id; label = "Item $id"; target = @{ kind = 'executable'; path = '%SystemRoot%\notepad.exe' } }
    }
    $path = Join-Path $work "$Name.json"
    @{ dock = $Dock; items = @($items) } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $path
    $path
}

function Start-Dock([string] $Name, [hashtable] $Dock, [string] $Ready = 'placement verified') {
    $config = New-Config $Name $Dock
    $log = Join-Path $work "$Name.log"
    $process = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch $Ready -Quiet) } 15
    [pscustomobject]@{
        Process  = $process
        Log      = $log
        Verified = $verified
        Dock     = [TestNative]::FindProcessWindow([uint32]$process.Id, '', 'RustDock')
    }
}

function Get-ArmedRegion([string] $Log) {
    $line = Select-String -Path $Log -Pattern 'trigger armed region=(\d+)x(\d+)@(-?\d+),(-?\d+)' | Select-Object -Last 1
    if (-not $line) { return $null }
    $parts = $line.Matches[0].Groups
    $left = [int]$parts[3].Value
    $top = [int]$parts[4].Value
    [pscustomobject]@{ Left = $left; Top = $top; Right = $left + [int]$parts[1].Value; Bottom = $top + [int]$parts[2].Value }
}

function New-RectFromSize([int] $Width, [int] $Height, [int] $Left, [int] $Top) {
    [pscustomobject]@{ Left = $Left; Top = $Top; Right = $Left + $Width; Bottom = $Top + $Height }
}

function Get-AppliedPlacements([string] $Log) {
    $pattern = 'placement applied monitor=(\S+) name=.*? dpi=(\d+) matched=(\w+) dock=(\d+)x(\d+)@(-?\d+),(-?\d+) trigger=(\d+)x(\d+)@(-?\d+),(-?\d+)'
    foreach ($line in @(Select-String -Path $Log -Pattern $pattern)) {
        $parts = $line.Matches[0].Groups
        [pscustomobject]@{
            Monitor = $parts[1].Value
            Dpi     = [int]$parts[2].Value
            Matched = $parts[3].Value
            Dock    = New-RectFromSize ([int]$parts[4].Value) ([int]$parts[5].Value) ([int]$parts[6].Value) ([int]$parts[7].Value)
            Trigger = New-RectFromSize ([int]$parts[8].Value) ([int]$parts[9].Value) ([int]$parts[10].Value) ([int]$parts[11].Value)
        }
    }
}

function Stop-Dock($Run) {
    if ($null -ne $Run -and -not $Run.Process.HasExited) {
        Stop-Process -Id $Run.Process.Id -Force
        [void]$Run.Process.WaitForExit(5000)
    }
}

function Test-Layout([string] $Case, $Monitor, [hashtable] $Dock, [string] $ExpectedMatch = 'Preferred') {
    $foreground = [TestNative]::GetForegroundWindow()
    $run = $null
    try {
        $run = Start-Dock ($Case -replace '[^\w\-]', '_') $Dock
        Start-Sleep -Milliseconds 300
        $expected = Get-ExpectedLayout $Monitor $Dock
        $dockRect = Get-WindowRect $run.Dock
        [void](Wait-Until { Get-ArmedRegion $run.Log } 3)
        $triggerRect = Get-ArmedRegion $run.Log
        $windowDpi = [TestNative]::GetDpiForWindow($run.Dock)
        $matched = Get-LogCount $run.Log "matched=$ExpectedMatch"
        $diverged = Get-LogCount $run.Log 'placement did not converge'
        $passed = $run.Verified -and (Test-SameRect $dockRect $expected.Dock) -and (Test-SameRect $triggerRect $expected.Trigger) `
            -and ($windowDpi -eq $Monitor.Dpi) -and ($matched -gt 0) -and ($diverged -eq 0)
        $detail = "dock=$(Format-Rect $dockRect) expected=$(Format-Rect $expected.Dock) trigger=$(Format-Rect $triggerRect) expected=$(Format-Rect $expected.Trigger) dpi=$windowDpi matched=${ExpectedMatch}:$($matched -gt 0)"
        Add-Check $Case $passed $detail
        Add-Check "$Case keeps the foreground" ([TestNative]::GetForegroundWindow() -eq $foreground)
    }
    catch {
        Add-Check $Case $false "$_"
    }
    finally {
        Stop-Dock $run
    }
}

$all = @(Get-Monitors)
$primary = $all | Where-Object Primary | Select-Object -First 1
$monitorIndexes = @($MonitorList -split ',' | ForEach-Object { [int]$_ })
$targets = @($all | Where-Object { $_.Index -in $monitorIndexes })
if ($IncludePrimary) {
    $targets += $primary
}
$first = $targets[0]

foreach ($monitor in $targets) {
    foreach ($edge in 'bottom', 'top', 'left', 'right') {
        $settings = @{ monitor = @{ device_path = $monitor.Id; name = $monitor.Name }; edge = $edge }
        Test-Layout "$($monitor.Name) $edge" $monitor $settings
    }
}

$variants = [ordered]@{
    'start alignment, offset 20' = @{ edge = 'bottom'; alignment = 'start'; offset = 20 }
    'end alignment, offset 20'   = @{ edge = 'top'; alignment = 'end'; offset = 20 }
    'margin 12'                  = @{ edge = 'left'; margin = 12 }
    'icon 64, spacing 0'         = @{ edge = 'right'; icon_size = 64; spacing = 0 }
    'full bounds'                = @{ edge = 'bottom'; use_work_area = $false }
    'trigger 4 px'               = @{ edge = 'bottom'; trigger_thickness = 4 }
    'trigger 80 px'              = @{ edge = 'bottom'; trigger_thickness = 80 }
    'trigger 4 px, full bounds'  = @{ edge = 'bottom'; trigger_thickness = 4; use_work_area = $false }
    'trigger 4000 px, top edge'  = @{ edge = 'top'; trigger_thickness = 4000 }
    'margin 2000'                = @{ edge = 'bottom'; margin = 2000 }
}
foreach ($name in $variants.Keys) {
    $settings = $variants[$name].Clone()
    $settings.monitor = @{ device_path = $first.Id; name = $first.Name }
    Test-Layout "$($first.Name) $name" $first $settings
}

$sameModel = @{ monitor = @{ device_path = '\\?\DISPLAY#GONE#0'; name = $first.Name }; edge = 'bottom' }
Test-Layout "$($first.Name) found by model name" $first $sameModel 'SameModel'

if ($IncludePrimary) {
    $missing = @{ monitor = @{ device_path = '\\?\DISPLAY#GONE#0'; name = 'No Such Monitor' }; edge = 'bottom' }
    Test-Layout 'unknown monitor falls back to the primary' $primary $missing 'Primary'
}

if ($Topology) {
    $run = $null
    $displayPaths = $null
    $detached = $false
    $subject = if ($TopologyMonitor -ge 0) { $all | Where-Object Index -eq $TopologyMonitor | Select-Object -First 1 } else { $first }
    if ($null -eq $subject) {
        throw "monitor index $TopologyMonitor not found"
    }
    $settings = @{ monitor = @{ device_path = $subject.Id; name = $subject.Name }; edge = 'bottom'; behavior = 'auto_hide' }
    try {
        $run = Start-Dock 'topology' $settings 'visibility started'
        $displayPaths = [DisplayTopology]::Capture()
        $before = @(Get-AppliedPlacements $run.Log)
        Add-Check 'auto-hide dock starts hidden on its monitor' ($run.Verified -and $before.Count -ge 1 -and $before[-1].Monitor -eq $subject.Id -and -not [TestNative]::IsWindowVisible($run.Dock))

        $displayPaths.ApplyWithout($subject.Device)
        $detached = $true
        $fellBack = Wait-Until { $now = @(Get-AppliedPlacements $run.Log); $now.Count -gt $before.Count -and $now[-1].Monitor -eq $primary.Id } 15
        $applied = @(Get-AppliedPlacements $run.Log)[-1]
        $expected = Get-ExpectedLayout $primary @{ edge = 'bottom' }
        $same = $fellBack -and (Test-SameRect $applied.Dock $expected.Dock) -and (Test-SameRect $applied.Trigger $expected.Trigger) -and ($applied.Dpi -eq $primary.Dpi) -and ($applied.Matched -eq 'Primary')
        Add-Check 'detached target: dock falls back to the primary at its DPI' $same "dock=$(Format-Rect $applied.Dock) expected=$(Format-Rect $expected.Dock) trigger=$(Format-Rect $applied.Trigger) expected=$(Format-Rect $expected.Trigger) dpi=$($applied.Dpi) matched=$($applied.Matched)"
        Add-Check 'detached target: the hidden dock stayed hidden' (-not [TestNative]::IsWindowVisible($run.Dock))

        $detachedCount = @(Get-AppliedPlacements $run.Log).Count
        $displayPaths.Restore()
        $detached = $false
        $returned = Wait-Until { $now = @(Get-AppliedPlacements $run.Log); $now.Count -gt $detachedCount -and $now[-1].Monitor -eq $subject.Id } 15
        Start-Sleep -Seconds 2
        $applied = @(Get-AppliedPlacements $run.Log)[-1]
        $expected = Get-ExpectedLayout $subject @{ edge = 'bottom' }
        $same = $returned -and (Test-SameRect $applied.Dock $expected.Dock) -and (Test-SameRect $applied.Trigger $expected.Trigger) -and ($applied.Dpi -eq $subject.Dpi) -and ($applied.Matched -eq 'Preferred')
        Add-Check 'reattached target: dock returns to it' $same "dock=$(Format-Rect $applied.Dock) expected=$(Format-Rect $expected.Dock) trigger=$(Format-Rect $applied.Trigger) expected=$(Format-Rect $expected.Trigger) dpi=$($applied.Dpi) matched=$($applied.Matched)"
        Add-Check 'reattached target: the hidden dock stayed hidden' (-not [TestNative]::IsWindowVisible($run.Dock))
        Add-Check 'placement never diverged during the topology change' ((Get-LogCount $run.Log 'placement did not converge') -eq 0)
    }
    catch {
        Add-Check 'topology' $false "$_"
    }
    finally {
        if ($detached) {
            try {
                $displayPaths.Restore()
            }
            catch {
                Write-Warning "restoring the captured topology failed ($_); falling back to DisplaySwitch /extend"
                & "$env:SystemRoot\System32\DisplaySwitch.exe" /extend
            }
        }
        Stop-Dock $run
    }
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
