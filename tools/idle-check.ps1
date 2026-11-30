param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0,
    [string] $Behavior = 'raise_on_hover',
    [int] $SettleSeconds = 10,
    [int] $Seconds = 60,
    [switch] $Framed,
    [ValidateSet('', 'system', 'light', 'dark')] [string] $Theme = ''
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path $Exe).Path
$work = Join-Path $repoRoot 'target\idle-check'
New-Item -ItemType Directory -Force -Path $work | Out-Null

$monitorLine = & $Exe --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" .* id=(.+)$')) {
    throw "monitor index $Monitor not found"
}
$config = Join-Path $work 'config.json'
$settings = @{ dock = @{ monitor = @{ device_path = $Matches[2]; name = $Matches[1] }; behavior = $Behavior } }
if ($Framed) { $settings.dock.framed = $true }
if ($Theme) { $settings.theme = $Theme }
$settings | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config

$log = Join-Path $work 'rustdock.log'
$rustdock = Start-Process -FilePath $Exe -ArgumentList @('--config', $config) -NoNewWindow -PassThru `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err"
try {
    Start-Sleep -Seconds $SettleSeconds
    $startup = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds 0
    $idle = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $rustdock.Id -Seconds $Seconds
    [pscustomobject]@{
        Exe                   = Split-Path $Exe -Leaf
        ExeMB                 = [math]::Round((Get-Item $Exe).Length / 1MB, 2)
        StartupPrivateBytesMB = $startup.PrivateBytesMB
        IdleSeconds           = $Seconds
        CpuMs                 = $idle.CpuMs
        ContextSwitchesPerSec = $idle.ContextSwitchesPerSec
        InputSwitchesPerSec   = $idle.InputSwitchesPerSec
        CursorMoved           = $idle.CursorMoved
        IdleOk                = $idle.IdleOk
        WorkingSetMB          = $idle.WorkingSetMB
        PrivateWorkingSetMB   = $idle.PrivateWorkingSetMB
        PrivateBytesMB        = $idle.PrivateBytesMB
        Handles               = $idle.Handles
        GdiObjects            = $idle.GdiObjects
        UserObjects           = $idle.UserObjects
        Threads               = $idle.Threads
    } | Format-List | Out-String | Write-Host
}
finally {
    if (-not $rustdock.HasExited) {
        Stop-Process -Id $rustdock.Id -Force
    }
}
