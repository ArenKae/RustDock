param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\check\rdcheck.exe'),
    [switch] $Refresh,
    [int] $Monitor = 0,
    [int] $Portrait = 2,
    [string] $Only = '',
    [string] $Skip = ''
)

$ErrorActionPreference = 'Stop'

$onlySteps = @($Only -split ',' | Where-Object { $_ })
$skipSteps = @($Skip -split ',' | Where-Object { $_ })

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\validation'
New-Item -ItemType Directory -Force -Path $work | Out-Null
$release = Join-Path $repoRoot 'target\release\rustdock.exe'
if ($Refresh -or -not (Test-Path $Exe)) {
    New-Item -ItemType Directory -Force -Path (Split-Path $Exe -Parent) | Out-Null
    Copy-Item -LiteralPath $release -Destination $Exe -Force
}
$Exe = (Resolve-Path $Exe).Path

$pwsh = (Get-Command pwsh).Source
$steps = @(
    @{ Name = 'startup'; Script = 'startup-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor) }
    @{ Name = 'placement'; Script = 'placement-check.ps1'; Arguments = @('-Exe', $Exe, '-MonitorList', "$Monitor,$Portrait") }
    @{ Name = 'hover'; Script = 'hover-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor, '-Crossings', 100, '-FastCrossings', 100) }
    @{ Name = 'lower'; Script = 'lower-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor, '-Other', $Portrait) }
    @{ Name = 'launch'; Script = 'launch-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor) }
    @{ Name = 'stack'; Script = 'stack-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor, '-Cycles', 200) }
    @{ Name = 'settings'; Script = 'settings-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor) }
    @{ Name = 'labels'; Script = 'label-check.ps1'; Arguments = @('-Exe', $Exe, '-MonitorList', "$Monitor") }
    @{ Name = 'icons'; Script = 'icon-check.ps1'; Arguments = @('-Exe', $Exe, '-MonitorList', "$Monitor") }
    @{ Name = 'slow'; Script = 'slow-location-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor) }
    @{ Name = 'session'; Script = 'session-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor) }
    @{ Name = 'persistence'; Script = 'persistence-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor) }
    @{ Name = 'fullscreen'; Script = 'fullscreen-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Portrait, '-Other', $Monitor) }
    @{ Name = 'explorer'; Script = 'explorer-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Portrait) }
    @{ Name = 'package'; Script = 'package-check.ps1'; Arguments = @('-Monitor', $Portrait) }
    @{ Name = 'idle-hover'; Script = 'idle-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor, '-Behavior', 'raise_on_hover') }
    @{ Name = 'idle-autohide'; Script = 'idle-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor, '-Behavior', 'auto_hide') }
    @{ Name = 'idle-ontop'; Script = 'idle-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Monitor, '-Behavior', 'always_on_top') }
    @{ Name = 'browser'; Script = 'browser-check.ps1'; Arguments = @('-Exe', $Exe, '-Monitor', $Portrait); Optional = $true }
    @{ Name = 'topology'; Script = 'placement-check.ps1'; Arguments = @('-Exe', $Exe, '-MonitorList', "$Portrait", '-Topology', '-TopologyMonitor', $Portrait); Optional = $true }
)

$results = [System.Collections.Generic.List[object]]::new()
foreach ($step in $steps) {
    if (($onlySteps.Count -gt 0 -and $step.Name -notin $onlySteps) -or $step.Name -in $skipSteps -or ($step.Optional -and $step.Name -notin $onlySteps)) {
        continue
    }
    $output = Join-Path $work "$($step.Name).txt"
    Write-Host "== $($step.Name)"
    $watch = [Diagnostics.Stopwatch]::StartNew()
    & $pwsh -NoProfile -File (Join-Path $PSScriptRoot $step.Script) @($step.Arguments) *>&1 | Tee-Object -FilePath $output | Out-Null
    $exitCode = $LASTEXITCODE
    $text = Get-Content -LiteralPath $output -Raw
    $summary = if ($text -match 'checks: (\d+), failed: (\d+)') { [pscustomobject]@{ Checks = [int]$Matches[1]; Failed = [int]$Matches[2] } }
    $idle = $step.Name -like 'idle-*'
    $idleOk = if ($idle) { $text -match 'IdleOk\s*:\s*True' } else { $null }
    $results.Add([pscustomobject]@{
            Step    = $step.Name
            Checks  = if ($summary) { $summary.Checks } else { $null }
            Failed  = if ($summary) { $summary.Failed } elseif ($idle) { if ($idleOk) { 0 } else { 1 } } else { $null }
            Seconds = [int]$watch.Elapsed.TotalSeconds
            Exit    = $exitCode
        })
    $last = $results[$results.Count - 1]
    Write-Host ("   checks={0} failed={1} seconds={2}" -f $last.Checks, $last.Failed, $last.Seconds)
}

$table = $results | Format-Table -AutoSize | Out-String
Set-Content -LiteralPath (Join-Path $work 'summary.txt') -Value $table
Write-Host $table
$problems = @($results | Where-Object { $null -eq $_.Failed -or $_.Failed -gt 0 })
Write-Host "steps: $($results.Count), with failures or no summary: $($problems.Count)"
