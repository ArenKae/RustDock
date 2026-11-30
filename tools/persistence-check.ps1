param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\debug\rustdock.exe'),
    [int] $Monitor = 0
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\persistence-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$config = Join-Path $work 'config.json'
$logs = Join-Path $work 'logs'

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

function Start-Dock([string] $ConfigPath, [string] $Name) {
    $stdout = Join-Path $work "$Name.out.txt"
    $stderr = Join-Path $work "$Name.err.txt"
    $process = Start-Process -FilePath $Exe -ArgumentList @('--config', $ConfigPath, '--monitor', $Monitor) `
        -NoNewWindow -PassThru -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    [pscustomobject]@{ Process = $process; Stdout = $stdout; Stderr = $stderr }
}

function Wait-Verified($Run) {
    Wait-Until { (Test-Path $Run.Stdout) -and (Select-String -Path $Run.Stdout -SimpleMatch 'placement verified' -Quiet) } 15
}

function Stop-Dock($Run) {
    if ($null -ne $Run -and -not $Run.Process.HasExited) {
        Stop-Process -Id $Run.Process.Id -Force
        [void]$Run.Process.WaitForExit(5000)
    }
}

function Get-Backups {
    @(Get-ChildItem -LiteralPath $work -Filter 'config.invalid-*.json' -ErrorAction SilentlyContinue)
}

$corrupted = '{ "dock": { "edge": "bottom" }, this is not json'
Set-Content -LiteralPath $config -Value $corrupted -NoNewline

$first = $null
try {
    $first = Start-Dock $config 'first'
    Add-Check 'starts with a corrupted config' (Wait-Verified $first)

    $backups = Get-Backups
    $backupText = if ($backups.Count -eq 1) { Get-Content -LiteralPath $backups[0].FullName -Raw } else { '' }
    Add-Check 'corrupted file is kept as a backup' (($backups.Count -eq 1) -and ($backupText -eq $corrupted)) ("backups=$($backups.Count)")

    $saved = Get-Content -LiteralPath $config -Raw | ConvertFrom-Json
    Add-Check 'config.json is rewritten with valid defaults' (($saved.version -eq 1) -and ($saved.items.Count -gt 0)) "items=$($saved.items.Count)"
    Add-Check 'the --monitor override is not persisted' ($null -eq $saved.dock.monitor)

    $logFile = Join-Path $logs 'rustdock.log'
    $logged = (Test-Path $logFile) -and (Select-String -Path $logFile -SimpleMatch 'rustdock starting' -Quiet) -and
        (Select-String -Path $logFile -SimpleMatch 'Unparseable' -Quiet)
    Add-Check 'file log records the start and the config issue' $logged $logFile

    $second = Start-Dock $config 'second'
    $exited = Wait-Until { $second.Process.HasExited } 10
    $message = (Test-Path $second.Stderr) -and (Select-String -Path $second.Stderr -SimpleMatch 'already running' -Quiet)
    Add-Check 'a second instance with the same config exits' ($exited -and $message) "exit_code=$(if ($exited) { $second.Process.ExitCode } else { 'still running' })"
    Stop-Dock $second
    Add-Check 'the first instance keeps running' (-not $first.Process.HasExited)

    $otherConfig = Join-Path $work 'other\config.json'
    $other = Start-Dock $otherConfig 'other'
    Add-Check 'a dock with a different config may run alongside' (Wait-Verified $other)
    Stop-Dock $other
}
catch {
    Add-Check 'first run' $false "$_"
}
finally {
    Stop-Dock $first
}

$third = $null
try {
    $third = Start-Dock $config 'third'
    Add-Check 'restarts with the rewritten config' (Wait-Verified $third)
    Add-Check 'no new backup for a valid config' ((Get-Backups).Count -eq 1)
    $previous = Join-Path $logs 'rustdock.old.log'
    $rotated = (Test-Path $previous) -and (Select-String -Path $previous -SimpleMatch 'Unparseable' -Quiet)
    Add-Check 'the previous run is kept as rustdock.old.log' $rotated
}
catch {
    Add-Check 'restart' $false "$_"
}
finally {
    Stop-Dock $third
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
