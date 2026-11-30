param(
    [string[]] $Variants = @('software', 'skia', 'skia-software'),
    [int] $IdleSeconds = 60,
    [int] $PostHoverSeconds = 30,
    [int] $LongIdleSeconds = 300,
    [int] $Cycles = 200,
    [switch] $SkipBuild,
    [switch] $SkipIdle,
    [switch] $SkipCycles,
    [switch] $SkipScreenshots,
    [switch] $SideBySide,
    [int] $SeriesIntervalSeconds = 30,
    [string] $ResultsName = 'results'
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$measureScript = Join-Path $repoRoot 'tools\measure.ps1'
$outDir = Join-Path $repoRoot 'target\bench'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

if (-not ('UiBench.User32' -as [type])) {
    Add-Type -Namespace UiBench -Name User32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)]
public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

[DllImport("user32.dll")]
public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

[DllImport("user32.dll")]
public static extern bool GetClientRect(IntPtr hWnd, out RECT rect);

[DllImport("user32.dll")]
public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);

[DllImport("user32.dll")]
public static extern IntPtr GetDC(IntPtr hWnd);

[DllImport("user32.dll")]
public static extern int ReleaseDC(IntPtr hWnd, IntPtr hdc);

[DllImport("gdi32.dll")]
public static extern bool BitBlt(IntPtr hdcDest, int xDest, int yDest, int width, int height, IntPtr hdcSrc, int xSrc, int ySrc, uint rop);
'@
}
Add-Type -AssemblyName System.Drawing

$results = [System.Collections.Generic.List[object]]::new()

function Get-VariantName([string] $Variant) {
    "ui-bench-$($Variant -replace '\+', '-')"
}

function Build-Variant([string] $Variant) {
    $features = $Variant -replace '\+', ','
    Write-Host "== build $Variant (features: $features)"
    & cargo build --release -p ui-bench --no-default-features --features $features
    if ($LASTEXITCODE -ne 0) {
        Write-Warning "build failed for $Variant"
        return $null
    }
    $exe = Join-Path $outDir "$(Get-VariantName $Variant).exe"
    Copy-Item -Path (Join-Path $repoRoot 'target\release\ui-bench.exe') -Destination $exe -Force
    $exe
}

function Start-Bench([string] $Exe, [string[]] $Arguments, [string] $Name) {
    $stdout = Join-Path $outDir "$Name.out.txt"
    $stderr = Join-Path $outDir "$Name.err.txt"
    $startArgs = @{
        FilePath               = $Exe
        PassThru               = $true
        RedirectStandardOutput = $stdout
        RedirectStandardError  = $stderr
    }
    if ($Arguments.Count -gt 0) {
        $startArgs.ArgumentList = $Arguments
    }
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $process = Start-Process @startArgs
    while ($process.MainWindowHandle -eq [IntPtr]::Zero) {
        if ($process.HasExited) {
            throw "$Name exited early: $(Get-Content -Raw -Path $stderr)"
        }
        if ($watch.Elapsed.TotalSeconds -gt 30) {
            throw "$Name showed no window within 30 s"
        }
        Start-Sleep -Milliseconds 10
        $process.Refresh()
    }
    [pscustomobject]@{
        Process   = $process
        StartupMs = $watch.ElapsedMilliseconds
        Stdout    = $stdout
    }
}

function Stop-Bench($Bench) {
    if ($null -ne $Bench -and -not $Bench.Process.HasExited) {
        Stop-Process -Id $Bench.Process.Id -Force
        [void]$Bench.Process.WaitForExit(5000)
    }
}

function Wait-Output([string] $Path, [string] $Text, [int] $TimeoutSeconds) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
        if ((Test-Path $Path) -and (Select-String -Path $Path -SimpleMatch $Text -Quiet)) {
            return
        }
        Start-Sleep -Milliseconds 250
    }
    throw "timed out waiting for '$Text' in $Path"
}

function Add-Result([string] $Variant, [string] $Run, [string] $Phase, $Bench, [int] $Seconds, [hashtable] $Extra = @{}) {
    Write-Host "   $Run / $Phase ($Seconds s)"
    $sample = & $measureScript -ProcessId $Bench.Process.Id -Seconds $Seconds
    $row = [ordered]@{ Variant = $Variant; Run = $Run; Phase = $Phase }
    foreach ($property in $sample.PSObject.Properties) {
        $row[$property.Name] = $property.Value
    }
    foreach ($key in $Extra.Keys) {
        $row[$key] = $Extra[$key]
    }
    $results.Add([pscustomobject]$row)
}

function Invoke-HoverSweep([IntPtr] $Window, [int] $Passes = 3) {
    $rect = [UiBench.User32+RECT]::new()
    [void][UiBench.User32]::GetClientRect($Window, [ref] $rect)
    $y = [int](($rect.Bottom - $rect.Top) / 2)
    for ($pass = 0; $pass -lt $Passes; $pass++) {
        for ($x = 0; $x -lt $rect.Right; $x += 8) {
            $lParam = [IntPtr](($y -shl 16) -bor ($x -band 0xFFFF))
            [void][UiBench.User32]::PostMessageW($Window, 0x0200, [IntPtr]::Zero, $lParam)
            Start-Sleep -Milliseconds 15
        }
    }
}

function Save-Screenshot([string] $Path) {
    [void][UiBench.User32]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
    $srcCopyWithLayeredWindows = [uint32]0x40CC0020
    $bitmap = [System.Drawing.Bitmap]::new(1600, 900)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $screen = [UiBench.User32]::GetDC([IntPtr]::Zero)
    $target = $graphics.GetHdc()
    try {
        [void][UiBench.User32]::BitBlt($target, 0, 0, 1600, 900, $screen, 340, 500, $srcCopyWithLayeredWindows)
    }
    finally {
        $graphics.ReleaseHdc($target)
        [void][UiBench.User32]::ReleaseDC([IntPtr]::Zero, $screen)
    }
    try {
        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    }
    finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Get-ThreadSwitchCounts([int] $Id) {
    $counts = @{}
    foreach ($thread in Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $Id") {
        $counts[[int]$thread.IDThread] = [long]$thread.ContextSwitchesPersec
    }
    $counts
}

function Get-SwitchDelta([hashtable] $Before, [hashtable] $After) {
    $delta = [long]0
    foreach ($threadId in $After.Keys) {
        $previous = if ($Before.ContainsKey($threadId)) { $Before[$threadId] } else { 0 }
        $delta += [math]::Max([long]0, $After[$threadId] - $previous)
    }
    $delta
}

function Invoke-SideBySide {
    $benches = @()
    try {
        for ($index = 0; $index -lt $Variants.Count; $index++) {
            $variant = $Variants[$index]
            $name = Get-VariantName $variant
            $exe = if ($SkipBuild) { Join-Path $outDir "$name.exe" } else { Build-Variant $variant }
            $position = "400,$(1250 - 160 * $index)"
            $bench = Start-Bench -Exe $exe -Arguments @('--dock-pos', $position) -Name "$name-series"
            $benches += [pscustomobject]@{ Variant = $variant; Bench = $bench }
        }
        Start-Sleep -Seconds 10
        $rounds = [math]::Max(1, [int]($LongIdleSeconds / $SeriesIntervalSeconds))
        for ($round = 1; $round -le $rounds; $round++) {
            $before = @(foreach ($entry in $benches) {
                    $entry.Bench.Process.Refresh()
                    [pscustomobject]@{
                        Cpu      = $entry.Bench.Process.TotalProcessorTime
                        Switches = Get-ThreadSwitchCounts $entry.Bench.Process.Id
                    }
                })
            $watch = [Diagnostics.Stopwatch]::StartNew()
            Start-Sleep -Seconds $SeriesIntervalSeconds
            for ($index = 0; $index -lt $benches.Count; $index++) {
                $entry = $benches[$index]
                $switches = Get-ThreadSwitchCounts $entry.Bench.Process.Id
                $elapsed = $watch.Elapsed.TotalSeconds
                $entry.Bench.Process.Refresh()
                $snapshot = & $measureScript -ProcessId $entry.Bench.Process.Id -Seconds 0
                $results.Add([pscustomobject]@{
                        Variant               = $entry.Variant
                        Run                   = 'series'
                        Phase                 = "t+$($round * $SeriesIntervalSeconds)s"
                        Seconds               = $SeriesIntervalSeconds
                        CpuMs                 = [math]::Round(($entry.Bench.Process.TotalProcessorTime - $before[$index].Cpu).TotalMilliseconds, 1)
                        ContextSwitchesPerSec = [math]::Round((Get-SwitchDelta $before[$index].Switches $switches) / $elapsed, 2)
                        WorkingSetMB          = $snapshot.WorkingSetMB
                        PrivateWorkingSetMB   = $snapshot.PrivateWorkingSetMB
                        PrivateBytesMB        = $snapshot.PrivateBytesMB
                        Handles               = $snapshot.Handles
                        GdiObjects            = $snapshot.GdiObjects
                        UserObjects           = $snapshot.UserObjects
                        Threads               = $snapshot.Threads
                    })
            }
            Write-Host "   round $round / $rounds"
        }
    }
    finally {
        foreach ($entry in $benches) {
            Stop-Bench $entry.Bench
        }
    }
}

if ($SideBySide) {
    Write-Host "== side by side: $($Variants -join ', ')"
    Invoke-SideBySide
    $Variants = @()
}

foreach ($variant in $Variants) {
    $name = Get-VariantName $variant
    $exe = if ($SkipBuild) { Join-Path $outDir "$name.exe" } else { Build-Variant $variant }
    if (-not $exe -or -not (Test-Path $exe)) {
        $results.Add([pscustomobject]@{ Variant = $variant; Run = 'build'; Phase = 'failed' })
        continue
    }
    $exeMB = [math]::Round((Get-Item $exe).Length / 1MB, 2)

    if (-not $SkipIdle) {
        Write-Host "== run $variant (idle profile)"
        $bench = $null
        try {
            $bench = Start-Bench -Exe $exe -Arguments @() -Name "$name-idle"
            Start-Sleep -Seconds 10
            Add-Result $variant 'idle' 'startup' $bench 0 @{ StartupMs = $bench.StartupMs; ExeMB = $exeMB }
            Add-Result $variant 'idle' 'idle' $bench $IdleSeconds
            $bench.Process.Refresh()
            $cpuBeforeSweep = $bench.Process.TotalProcessorTime
            Invoke-HoverSweep $bench.Process.MainWindowHandle
            $bench.Process.Refresh()
            $sweepCpuMs = [math]::Round(($bench.Process.TotalProcessorTime - $cpuBeforeSweep).TotalMilliseconds, 1)
            $results.Add([pscustomobject]@{ Variant = $variant; Run = 'idle'; Phase = 'hover-sweep'; CpuMs = $sweepCpuMs })
            Add-Result $variant 'idle' 'post-hover' $bench $PostHoverSeconds
            if ($LongIdleSeconds -gt 0) {
                Add-Result $variant 'idle' 'long-idle' $bench $LongIdleSeconds
            }
        }
        catch {
            Write-Warning "$variant idle run failed: $_"
            $results.Add([pscustomobject]@{ Variant = $variant; Run = 'idle'; Phase = "error: $_" })
        }
        finally {
            Stop-Bench $bench
        }
    }

    if (-not $SkipCycles) {
        foreach ($mode in 'reuse', 'recreate') {
            Write-Host "== run $variant (stack $mode x $Cycles x 2)"
            $bench = $null
            try {
                $arguments = @(
                    '--stack-mode', $mode,
                    '--cycle-stack', $Cycles,
                    '--cycle-batches', 2,
                    '--cycle-delay-ms', 15000,
                    '--batch-pause-ms', 15000
                )
                $bench = Start-Bench -Exe $exe -Arguments $arguments -Name "$name-$mode"
                $timeout = [int]($Cycles * 0.4) + 60
                Start-Sleep -Seconds 12
                Add-Result $variant $mode 'before-cycles' $bench 0
                Wait-Output $bench.Stdout 'batch-done 1' $timeout
                Start-Sleep -Seconds 3
                Add-Result $variant $mode "after-$Cycles" $bench 0
                Wait-Output $bench.Stdout 'cycle-done' $timeout
                Start-Sleep -Seconds 3
                Add-Result $variant $mode "after-$(2 * $Cycles)-idle" $bench $IdleSeconds
            }
            catch {
                Write-Warning "$variant $mode run failed: $_"
                $results.Add([pscustomobject]@{ Variant = $variant; Run = $mode; Phase = "error: $_" })
            }
            finally {
                Stop-Bench $bench
            }
        }
    }

    if (-not $SkipScreenshots) {
        foreach ($style in 'opaque', 'translucent') {
            $bench = $null
            try {
                $arguments = @('--backdrop', '--open-stack', '--hover-index', 2)
                if ($style -eq 'translucent') {
                    $arguments += '--translucent'
                }
                $bench = Start-Bench -Exe $exe -Arguments $arguments -Name "$name-shot-$style"
                Start-Sleep -Seconds 3
                Save-Screenshot (Join-Path $outDir "$name-$style.png")
            }
            catch {
                Write-Warning "$variant $style screenshot failed: $_"
            }
            finally {
                Stop-Bench $bench
            }
        }
    }
}

$columns = @(
    'Variant', 'Run', 'Phase', 'ExeMB', 'StartupMs', 'Seconds', 'CpuMs', 'CpuPercentOneCore',
    'ContextSwitchesPerSec', 'WorkingSetMB', 'PrivateWorkingSetMB', 'PrivateBytesMB',
    'Handles', 'GdiObjects', 'UserObjects', 'Threads'
)
$table = $results | Select-Object -Property $columns
$csv = Join-Path $outDir "$ResultsName.csv"
$table | Export-Csv -Path $csv -NoTypeInformation
$table | Format-Table -AutoSize | Out-String -Width 400 | Write-Host
Write-Host "results: $csv"
