[CmdletBinding(DefaultParameterSetName = 'Name')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Name')]
    [string] $ProcessName,

    [Parameter(Mandatory, ParameterSetName = 'Id')]
    [int] $ProcessId,

    [ValidateRange(0, 86400)]
    [int] $Seconds = 60
)

$ErrorActionPreference = 'Stop'

if (-not ('RustDockMeasure.User32' -as [type])) {
    Add-Type -Namespace RustDockMeasure -Name User32 -MemberDefinition @'
[DllImport("user32.dll")]
public static extern uint GetGuiResources(IntPtr hProcess, uint flags);
[StructLayout(LayoutKind.Sequential)]
public struct Point { public int X; public int Y; }
[DllImport("user32.dll")]
public static extern bool GetCursorPos(out Point point);
[DllImport("kernel32.dll")]
static extern IntPtr OpenThread(uint access, bool inherit, uint id);
[DllImport("kernel32.dll")]
static extern bool CloseHandle(IntPtr handle);
[DllImport("kernel32.dll")]
static extern int GetThreadDescription(IntPtr thread, out IntPtr text);
[DllImport("kernel32.dll")]
static extern IntPtr LocalFree(IntPtr memory);
public static string ThreadName(uint id) {
    IntPtr thread = OpenThread(0x0800, false, id);
    if (thread == IntPtr.Zero) return "";
    try {
        IntPtr text;
        if (GetThreadDescription(thread, out text) < 0) return "";
        string name = Marshal.PtrToStringUni(text);
        LocalFree(text);
        return name ?? "";
    } finally { CloseHandle(thread); }
}
'@
}

$INPUT_THREAD = 'rustdock-trigger'
$CURSOR_SAMPLES = 20

function Get-CursorKey {
    $point = [RustDockMeasure.User32+Point]::new()
    [void][RustDockMeasure.User32]::GetCursorPos([ref] $point)
    "$($point.X),$($point.Y)"
}

function Get-ThreadSwitchCounts([int] $Id) {
    $counts = @{}
    foreach ($thread in Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Thread -Filter "IDProcess = $Id") {
        $counts[[int]$thread.IDThread] = [long]$thread.ContextSwitchesPersec
    }
    $counts
}

function Get-SwitchDelta([hashtable] $Before, [hashtable] $After, [int[]] $Only = $null) {
    $delta = [long]0
    foreach ($threadId in $After.Keys) {
        if ($null -ne $Only -and $threadId -notin $Only) {
            continue
        }
        $previous = if ($Before.ContainsKey($threadId)) { $Before[$threadId] } else { 0 }
        $delta += [math]::Max([long]0, $After[$threadId] - $previous)
    }
    $delta
}

$process = if ($PSCmdlet.ParameterSetName -eq 'Id') {
    Get-Process -Id $ProcessId
}
else {
    $matching = @(Get-Process -Name $ProcessName)
    if ($matching.Count -gt 1) {
        Write-Warning "$($matching.Count) processes named '$ProcessName'; measuring PID $($matching[0].Id)"
    }
    $matching[0]
}

$cpuMs = $null
$cpuPercent = $null
$switchesPerSecond = $null
$inputSwitchesPerSecond = $null
$otherSwitchesPerSecond = $null
$cursorMoved = $null
$idleOk = $null
$busyThreads = $null

if ($Seconds -gt 0) {
    $process.Refresh()
    $cpuStart = $process.TotalProcessorTime
    $switchesStart = Get-ThreadSwitchCounts $process.Id
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $positions = [System.Collections.Generic.HashSet[string]]::new()
    [void]$positions.Add((Get-CursorKey))
    for ($sample = 1; $sample -le $CURSOR_SAMPLES; $sample++) {
        $remaining = $Seconds * 1000 * $sample / $CURSOR_SAMPLES - $watch.ElapsedMilliseconds
        if ($remaining -gt 0) {
            Start-Sleep -Milliseconds $remaining
        }
        [void]$positions.Add((Get-CursorKey))
    }
    $cursorMoved = $positions.Count -gt 1
    $switchesEnd = Get-ThreadSwitchCounts $process.Id
    $watch.Stop()
    $process.Refresh()

    $elapsed = $watch.Elapsed.TotalSeconds
    $cpuMs = [math]::Round(($process.TotalProcessorTime - $cpuStart).TotalMilliseconds, 1)
    $cpuPercent = [math]::Round($cpuMs / ($elapsed * 10), 3)
    $switchesPerSecond = [math]::Round((Get-SwitchDelta $switchesStart $switchesEnd) / $elapsed, 2)
    $inputThreads = @($switchesEnd.Keys | Where-Object { [RustDockMeasure.User32]::ThreadName([uint32]$_) -eq $INPUT_THREAD })
    $inputSwitches = if ($inputThreads.Count -gt 0) { Get-SwitchDelta $switchesStart $switchesEnd $inputThreads } else { 0 }
    $inputSwitchesPerSecond = [math]::Round($inputSwitches / $elapsed, 2)
    $otherSwitchesPerSecond = [math]::Round($switchesPerSecond - $inputSwitchesPerSecond, 2)
    $busiest = foreach ($threadId in $switchesEnd.Keys) {
        $rate = (Get-SwitchDelta $switchesStart $switchesEnd @($threadId)) / $elapsed
        if ($rate -ge 1) {
            $name = [RustDockMeasure.User32]::ThreadName([uint32]$threadId)
            [pscustomobject]@{ Name = if ($name) { $name } else { "thread $threadId" }; Rate = [math]::Round($rate, 1) }
        }
    }
    $busyThreads = (@($busiest) | Sort-Object Rate -Descending | ForEach-Object { "$($_.Name)=$($_.Rate)/s" }) -join ' '
    $idleOk = ($cpuMs -lt 50) -and ($otherSwitchesPerSecond -lt 1) -and ($cursorMoved -or $inputSwitchesPerSecond -lt 1)
}

$process.Refresh()
$perf = Get-CimInstance -ClassName Win32_PerfRawData_PerfProc_Process -Filter "IDProcess = $($process.Id)"

[pscustomobject]@{
    Process               = $process.ProcessName
    Id                    = $process.Id
    Seconds               = $Seconds
    CpuMs                 = $cpuMs
    CpuPercentOneCore     = $cpuPercent
    ContextSwitchesPerSec = $switchesPerSecond
    InputSwitchesPerSec   = $inputSwitchesPerSecond
    OtherSwitchesPerSec   = $otherSwitchesPerSecond
    CursorMoved           = $cursorMoved
    IdleOk                = $idleOk
    BusyThreads           = $busyThreads
    WorkingSetMB          = [math]::Round($process.WorkingSet64 / 1MB, 1)
    PrivateWorkingSetMB   = [math]::Round($perf.WorkingSetPrivate / 1MB, 1)
    PrivateBytesMB        = [math]::Round($process.PrivateMemorySize64 / 1MB, 1)
    Handles               = $process.HandleCount
    GdiObjects            = [RustDockMeasure.User32]::GetGuiResources($process.Handle, 0)
    UserObjects           = [RustDockMeasure.User32]::GetGuiResources($process.Handle, 1)
    Threads               = $process.Threads.Count
}
