param(
    [string] $Exe = (Join-Path $PSScriptRoot '..\target\release\rustdock.exe'),
    [int] $Monitor = 0,
    [string[]] $Behaviors = @('auto_hide', 'raise_on_hover', 'always_on_top'),
    [int] $Runs = 3,
    [int] $WatchMilliseconds = 3000,
    [switch] $Framed,
    [ValidateSet('', 'system', 'light', 'dark')] [string] $Theme = ''
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\startup-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null
$copy = Join-Path $work 'rdstartup.exe'
Copy-Item -LiteralPath (Resolve-Path $Exe).Path -Destination $copy

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -Namespace StartupCheck -Name Sampler -MemberDefinition @'
[DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
[DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
[DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr hwnd, System.Text.StringBuilder text, int count);
delegate bool EnumProc(IntPtr hwnd, IntPtr data);
[StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
public static string Sample(uint pid) {
    string found = "";
    EnumWindows((hwnd, data) => {
        uint owner; GetWindowThreadProcessId(hwnd, out owner);
        if (owner != pid) return true;
        var text = new System.Text.StringBuilder(64); GetWindowTextW(hwnd, text, 64);
        if (text.ToString() != "RustDock") return true;
        RECT r; GetWindowRect(hwnd, out r);
        found = (IsWindowVisible(hwnd) ? "visible" : "hidden") + " " + r.Left + " " + r.Top + " " + (r.Right - r.Left) + " " + (r.Bottom - r.Top);
        return false;
    }, IntPtr.Zero);
    return found;
}
'@

$checks = [System.Collections.Generic.List[object]]::new()

function Add-Check([string] $Behavior, [string] $Name, [bool] $Passed, [string] $Detail = '') {
    $result = if ($Passed) { 'PASS' } else { 'FAIL' }
    $checks.Add([pscustomobject]@{ Behavior = $Behavior; Check = $Name; Result = $result; Detail = $Detail })
    Write-Host ("  [{0}] {1}: {2} {3}" -f $Behavior, $result, $Name, $Detail)
}

$monitors = foreach ($line in @(& $copy --list-monitors | Out-String -Stream)) {
    if ($line -match '^(\d+): \S+ name="([^"]*)" .* bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) .* id=(.+)$') {
        [pscustomobject]@{
            Index = [int]$Matches[1]; Name = $Matches[2]; Id = $Matches[7]
            Left = [int]$Matches[5]; Top = [int]$Matches[6]; Right = [int]$Matches[5] + [int]$Matches[3]; Bottom = [int]$Matches[6] + [int]$Matches[4]
        }
    }
}
$target = $monitors | Where-Object Index -eq $Monitor | Select-Object -First 1
if (-not $target) {
    throw "monitor index $Monitor not found"
}
Write-Host "== $($target.Name)"

function Test-OnAnyScreen($Rect) {
    foreach ($screen in $monitors) {
        if ($Rect.Left -lt $screen.Right -and $Rect.Left + $Rect.Width -gt $screen.Left -and $Rect.Top -lt $screen.Bottom -and $Rect.Top + $Rect.Height -gt $screen.Top) {
            return $true
        }
    }
    $false
}

foreach ($behavior in $Behaviors) {
    Write-Host "== $behavior"
    $flashes = 0
    $strays = 0
    $hiddenAtEnd = 0
    $visibleAtEnd = 0
    $samples = 0
    $details = [System.Collections.Generic.List[string]]::new()
    for ($run = 1; $run -le $Runs; $run++) {
        $config = Join-Path $work "$behavior-$run.json"
        $settings = @{
            dock  = @{ monitor = @{ device_path = $target.Id; name = $target.Name }; edge = 'bottom'; behavior = $behavior }
            items = @(1..6 | ForEach-Object { @{ id = $_; label = "Item $_"; target = @{ kind = 'executable'; path = '%SystemRoot%\notepad.exe' } } })
        }
        if ($Framed) { $settings.dock.framed = $true }
        if ($Theme) { $settings.theme = $Theme }
        $settings | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $config
        $log = Join-Path $work "$behavior-$run.log"
        $process = Start-Process -FilePath $copy -ArgumentList @('--config', $config) -NoNewWindow -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err"
        try {
            $watch = [Diagnostics.Stopwatch]::StartNew()
            $changes = [System.Collections.Generic.List[string]]::new()
            $last = $null
            $seen = [System.Collections.Generic.List[object]]::new()
            while ($watch.ElapsedMilliseconds -lt $WatchMilliseconds) {
                $state = [StartupCheck.Sampler]::Sample([uint32]$process.Id)
                if ($state -ne $last) {
                    $changes.Add(("{0,5} ms  {1}" -f $watch.ElapsedMilliseconds, $(if ($state) { $state } else { '(no window yet)' })))
                    $last = $state
                    $samples++
                    if ($state -match '^(visible|hidden) (-?\d+) (-?\d+) (\d+) (\d+)$') {
                        $seen.Add([pscustomobject]@{ Visible = $Matches[1] -eq 'visible'; Left = [int]$Matches[2]; Top = [int]$Matches[3]; Width = [int]$Matches[4]; Height = [int]$Matches[5] })
                    }
                }
                Start-Sleep -Milliseconds 2
            }
            $final = Select-String -Path $log -Pattern 'placement applied .* dock=(\d+)x(\d+)@(-?\d+),(-?\d+)' | Select-Object -Last 1
            $expected = if ($final) { [pscustomobject]@{ Width = [int]$final.Matches[0].Groups[1].Value; Height = [int]$final.Matches[0].Groups[2].Value; Left = [int]$final.Matches[0].Groups[3].Value; Top = [int]$final.Matches[0].Groups[4].Value } }
            $onScreen = @($seen | Where-Object { $_.Visible -and (Test-OnAnyScreen $_) })
            if ($behavior -eq 'auto_hide') {
                if ($onScreen.Count -gt 0) { $flashes++; $details.Add("run ${run}: visible on screen: $(($changes | Where-Object { $_ -match 'visible' }) -join ' | ')") }
                if ($last -match '^hidden') { $hiddenAtEnd++ }
            }
            else {
                $wrong = @($onScreen | Where-Object { $expected -and ($_.Left -ne $expected.Left -or $_.Top -ne $expected.Top -or $_.Width -ne $expected.Width -or $_.Height -ne $expected.Height) })
                if ($wrong.Count -gt 0) { $strays++; $details.Add("run ${run}: visible at a rect other than the final one: $(($changes | Where-Object { $_ -match 'visible' }) -join ' | ')") }
                if ($last -match '^visible') { $visibleAtEnd++ }
            }
        }
        finally {
            if (-not $process.HasExited) { Stop-Process -Id $process.Id -Force }
        }
    }
    if ($behavior -eq 'auto_hide') {
        Add-Check $behavior "the window is never visible on a screen during startup ($Runs runs)" ($flashes -eq 0) ($details -join ' || ')
        Add-Check $behavior 'the window ends hidden' ($hiddenAtEnd -eq $Runs) "hidden=$hiddenAtEnd/$Runs"
    }
    else {
        Add-Check $behavior "the window only ever appears at its final rectangle ($Runs runs)" ($strays -eq 0) ($details -join ' || ')
        Add-Check $behavior 'the window ends visible' ($visibleAtEnd -eq $Runs) "visible=$visibleAtEnd/$Runs"
    }
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
