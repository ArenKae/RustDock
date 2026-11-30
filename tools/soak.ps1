param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 2,
    [double] $Hours = 2,
    [int] $IntervalSeconds = 300,
    [int] $SampleSeconds = 10
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\soak'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdsoak.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}

$line = & $copy --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($line -match 'name="([^"]*)" primary=\w+ dpi=(\d+) .* id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$monitorId = $Matches[3]

$config = Join-Path $work 'config.json'
@{
    dock  = @{ monitor = @{ device_path = $monitorId; name = $monitorName }; edge = 'bottom' }
    items = @(
        @{ id = 1; label = 'Notepad'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\notepad.exe' } },
        @{ id = 2; label = 'Task Manager'; target = @{ kind = 'executable'; path = '%SystemRoot%\System32\Taskmgr.exe' } },
        @{ id = 3; label = 'Windows'; target = @{ kind = 'folder'; path = '%SystemRoot%'; open_as = 'stack' } },
        @{ id = 4; label = 'Recycle Bin'; target = @{ kind = 'shell'; parsing_name = '::{645FF040-5081-101B-9F08-00AA002F954E}' } },
        @{ id = 5; label = 'This PC'; target = @{ kind = 'shell'; parsing_name = '::{20D04FE0-3AEA-1069-A2D8-08002B30309D}' } },
        @{ id = 6; label = 'Missing'; target = @{ kind = 'file'; path = 'C:\No\Such\File.txt' } }
    )
} | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config

$log = Join-Path $work 'rustdock.log'
$csv = Join-Path $work 'samples.csv'
$summary = Join-Path $work 'summary.txt'
$process = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$watch = [Diagnostics.Stopwatch]::StartNew()
while ($watch.Elapsed.TotalSeconds -lt 20 -and -not (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet -ErrorAction SilentlyContinue)) {
    Start-Sleep -Milliseconds 200
}
Start-Sleep -Seconds 1
$sink = [TestNative]::FindProcessWindow([uint32]$process.Id, 'RustDock.EventSink', '')

$started = Get-Date
$deadline = $started.AddHours($Hours)
$rows = [System.Collections.Generic.List[object]]::new()
Write-Host ("soak started {0:s} pid={1} monitor={2} until {3:s}" -f $started, $process.Id, $monitorName, $deadline)

try {
    while ($true) {
        $now = Get-Date
        $responsive = if ($sink -ne [IntPtr]::Zero) { [TestNative]::SendWithTimeout($sink, 0, 0, 0, 3000) -ge 0 } else { $false }
        $sample = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $process.Id -Seconds $SampleSeconds
        $process.Refresh()
        $problems = @(Select-String -Path $log, "$log.err" -Pattern ' (WARN|ERROR) |panicked' -ErrorAction SilentlyContinue).Count
        $row = [pscustomobject]@{
            Time          = $now.ToString('s')
            Minutes       = [math]::Round(($now - $started).TotalMinutes, 1)
            Responsive    = $responsive
            IdleOk        = $sample.IdleOk
            CpuMs         = $sample.CpuMs
            TotalCpuSec   = [math]::Round($process.TotalProcessorTime.TotalSeconds, 2)
            WakeupsPerSec = $sample.OtherSwitchesPerSec
            InputWakeups  = $sample.InputSwitchesPerSec
            CursorMoved   = $sample.CursorMoved
            WorkingSetMB  = $sample.WorkingSetMB
            PrivateMB     = $sample.PrivateBytesMB
            Handles       = $sample.Handles
            Gdi           = $sample.GdiObjects
            User          = $sample.UserObjects
            Threads       = $sample.Threads
            LogProblems   = $problems
        }
        $rows.Add($row)
        $row | Export-Csv -LiteralPath $csv -Append -NoTypeInformation
        Write-Host ("{0} min={1} ok={2} resp={3} cpu_ms={4} wake={5} ws={6} priv={7} handles={8} gdi={9} user={10} thr={11} problems={12}" -f $row.Time, $row.Minutes, $row.IdleOk, $row.Responsive, $row.CpuMs, $row.WakeupsPerSec, $row.WorkingSetMB, $row.PrivateMB, $row.Handles, $row.Gdi, $row.User, $row.Threads, $row.LogProblems)
        if ($process.HasExited) {
            Write-Host "the dock exited with code $($process.ExitCode)"
            break
        }
        $next = $now.AddSeconds($IntervalSeconds)
        if ($next -ge $deadline) { break }
        $wait = ($next - (Get-Date)).TotalSeconds
        if ($wait -gt 0) { Start-Sleep -Seconds $wait }
    }
}
finally {
    $alive = -not $process.HasExited
    $process.Refresh()
    $first = $rows[0]
    $last = $rows[$rows.Count - 1]
    $gaps = 0
    for ($index = 1; $index -lt $rows.Count; $index++) {
        if (($rows[$index].Minutes - $rows[$index - 1].Minutes) * 60 -gt 2 * $IntervalSeconds) { $gaps++ }
    }
    $lines = @(
        "soak: $($rows.Count) samples over $($last.Minutes) minutes on $monitorName (planned $Hours h, every $IntervalSeconds s, sampled for $SampleSeconds s)"
        "alive at the end: $alive"
        "responsive in every sample: $(@($rows | Where-Object { -not $_.Responsive }).Count -eq 0)"
        "idle in every sample: $(@($rows | Where-Object { -not $_.IdleOk }).Count -eq 0) (not idle: $(@($rows | Where-Object { -not $_.IdleOk }).Count))"
        "gaps longer than twice the interval (sleep or stall): $gaps"
        "working set MB: first $($first.WorkingSetMB), last $($last.WorkingSetMB), max $(($rows | Measure-Object WorkingSetMB -Maximum).Maximum)"
        "private bytes MB: first $($first.PrivateMB), last $($last.PrivateMB), max $(($rows | Measure-Object PrivateMB -Maximum).Maximum)"
        "handles: first $($first.Handles), last $($last.Handles), max $(($rows | Measure-Object Handles -Maximum).Maximum)"
        "GDI objects: first $($first.Gdi), last $($last.Gdi), max $(($rows | Measure-Object Gdi -Maximum).Maximum)"
        "USER objects: first $($first.User), last $($last.User), max $(($rows | Measure-Object User -Maximum).Maximum)"
        "threads: first $($first.Threads), last $($last.Threads), max $(($rows | Measure-Object Threads -Maximum).Maximum)"
        "total CPU seconds: $($last.TotalCpuSec) over $($last.Minutes) minutes"
        "worst wakeups per second in a sample: $(($rows | Measure-Object WakeupsPerSec -Maximum).Maximum)"
        "warnings, errors or panics logged: $($last.LogProblems)"
    )
    Set-Content -LiteralPath $summary -Value $lines
    $lines | ForEach-Object { Write-Host $_ }
    if ($alive) { Stop-Process -Id $process.Id -Force }
}
