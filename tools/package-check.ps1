param(
    [string] $Zip = '',
    [int] $Monitor = 2
)

$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$work = Join-Path $repoRoot 'target\package-check'
if (Test-Path $work) {
    Remove-Item -LiteralPath $work -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $work | Out-Null

if (-not ('TestNative' -as [type])) {
    Add-Type -Path (Join-Path $PSScriptRoot 'TestNative.cs')
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -Namespace PackageCheck -Name Icons -MemberDefinition @'
[DllImport("shell32.dll", CharSet = CharSet.Unicode)] public static extern uint ExtractIconEx(string file, int index, IntPtr[] large, IntPtr[] small, uint count);
'@
[void][TestNative]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))

$WM_QUERYENDSESSION = 0x0011
$WM_ENDSESSION = 0x0016
$REQUIRED_FILES = 'README.txt', 'rustdock.exe', 'msvcp140.dll', 'vcruntime140.dll'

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
        Start-Sleep -Milliseconds 100
    }
    $null
}

function Get-Subsystem([string] $Path) {
    $bytes = [IO.File]::ReadAllBytes($Path)
    $header = [BitConverter]::ToInt32($bytes, 0x3C)
    [BitConverter]::ToUInt16($bytes, $header + 24 + 68)
}

if (-not $Zip) {
    $Zip = @(Get-ChildItem -LiteralPath (Join-Path $repoRoot 'dist') -Filter 'RustDock-*-x64.zip' -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTime -Descending)[0].FullName
}
if (-not $Zip -or -not (Test-Path -LiteralPath $Zip)) {
    throw 'no package found; run tools\package.ps1 first'
}
$Zip = (Resolve-Path $Zip).Path
$expectedVersion = [IO.Path]::GetFileNameWithoutExtension($Zip) -replace '^RustDock-(.+)-x64$', '$1'

$monitorLine = & (Join-Path $repoRoot 'target\release\rustdock.exe') --list-monitors | Where-Object { $_ -match "^${Monitor}: " }
if (-not ($monitorLine -match 'name="([^"]*)" primary=\w+ dpi=\d+ bounds=(\d+)x(\d+)@(-?\d+),(-?\d+) ')) {
    throw "monitor index $Monitor not found"
}
$monitorName = $Matches[1]
$screen = [pscustomobject]@{ Left = [int]$Matches[4]; Top = [int]$Matches[5]; Right = [int]$Matches[4] + [int]$Matches[2]; Bottom = [int]$Matches[5] + [int]$Matches[3] }
Write-Host "== $monitorName"

$process = $null
try {
    Write-Host '-- archive'
    $hashFile = "$Zip.sha256"
    $recorded = if (Test-Path $hashFile) { ((Get-Content -LiteralPath $hashFile -Raw).Trim() -split '\s+')[0] }
    $actual = (Get-FileHash -LiteralPath $Zip -Algorithm SHA256).Hash.ToLowerInvariant()
    Add-Check 'the recorded SHA-256 matches the zip' ($recorded -eq $actual) "sha256=$actual"

    $archive = [IO.Compression.ZipFile]::OpenRead($Zip)
    try {
        $entries = @($archive.Entries | ForEach-Object { $_.FullName -replace '^[^/]+/', '' } | Sort-Object)
    }
    finally { $archive.Dispose() }
    Add-Check 'the archive holds the program, the readme and the runtime, nothing else' (($entries -join ',') -eq (($REQUIRED_FILES | Sort-Object) -join ',')) "entries=$($entries -join ', ')"

    $folder = Join-Path $work 'Unpacked Folder'
    [IO.Compression.ZipFile]::ExtractToDirectory($Zip, $folder)
    $package = @(Get-ChildItem -LiteralPath $folder -Directory)[0].FullName
    $exe = Join-Path $package 'rustdock.exe'
    Add-Check 'the archive unpacks to one named folder' (Test-Path $exe) $package

    $info = (Get-Item $exe).VersionInfo
    Add-Check 'the program reports the packaged version' ($info.FileVersion -eq $expectedVersion) "file_version=$($info.FileVersion) product=$($info.ProductName)"
    Add-Check 'the program is a GUI-subsystem executable' ((Get-Subsystem $exe) -eq 2)
    $icons = [PackageCheck.Icons]::ExtractIconEx($exe, -1, $null, $null, 0)
    Add-Check 'the program carries its icon' ($icons -ge 1) "icons=$icons"
    $readme = Get-Content -LiteralPath (Join-Path $package 'README.txt') -Raw
    Add-Check 'the readme names the version and has no placeholder left' ($readme.Contains($expectedVersion) -and -not $readme.Contains('{'))

    Write-Host '-- command line'
    $listed = @(& $exe --list-monitors | Out-String -Stream | Where-Object { $_ })
    Add-Check '--list-monitors prints every monitor' ($listed.Count -ge 1) "monitors=$($listed.Count)"
    $stderr = Join-Path $work 'bad-argument.err'
    $bad = Start-Process -FilePath $exe -ArgumentList '--nonsense' -Wait -PassThru -NoNewWindow -RedirectStandardError $stderr -RedirectStandardOutput (Join-Path $work 'bad-argument.out')
    Add-Check 'an unknown argument is rejected with exit code 2 and a message' ($bad.ExitCode -eq 2 -and (Get-Content -LiteralPath $stderr -Raw) -match 'unknown argument') "exit_code=$($bad.ExitCode)"

    Write-Host '-- first run in an empty profile'
    $profile = Join-Path $work 'Fresh Profile'
    $config = Join-Path $profile 'config.json'
    $log = Join-Path $work 'run.log'
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $arguments = "--config `"$config`" --monitor $Monitor"
    $process = Start-Process -FilePath $exe -ArgumentList $arguments -NoNewWindow -PassThru `
        -RedirectStandardOutput $log -RedirectStandardError "$log.err"
    $verified = Wait-Until { (Test-Path $log) -and (Select-String -Path $log -SimpleMatch 'placement verified' -Quiet) } 20
    $startupMs = [int]$watch.ElapsedMilliseconds
    Add-Check 'the dock starts from the unpacked folder' ([bool]$verified) "ready_after_ms=$startupMs"
    Start-Sleep -Milliseconds 500
    $text = Get-Content -LiteralPath $log -Raw
    Add-Check 'the first run creates its config and log in the profile folder' ((Test-Path $config) -and (Test-Path (Join-Path $profile 'logs\rustdock.log')))
    Add-Check 'the first run starts from the defaults' ($text -match 'no config file yet, using defaults')
    Add-Check 'the first run logs no warnings, errors or panics' ($text -notmatch ' (WARN|ERROR) |panicked') (($text -split "`n" | Where-Object { $_ -match ' (WARN|ERROR) |panicked' } | Select-Object -First 2) -join ' | ')

    $dock = [TestNative]::FindProcessWindow([uint32]$process.Id, '', 'RustDock')
    $rect = [TestNative+RECT]::new()
    if ($dock -ne [IntPtr]::Zero) { [void][TestNative]::GetWindowRect($dock, [ref] $rect) }
    Add-Check 'the dock window is on the chosen monitor' ($dock -ne [IntPtr]::Zero -and $rect.Left -ge $screen.Left -and $rect.Right -le $screen.Right -and $rect.Top -ge $screen.Top -and $rect.Bottom -le $screen.Bottom) "dock=$($rect.Left),$($rect.Top)-$($rect.Right),$($rect.Bottom)"

    $process.Refresh()
    $modules = @($process.Modules | Where-Object { $_.ModuleName -in 'msvcp140.dll', 'vcruntime140.dll' })
    $fromPackage = @($modules | Where-Object { [IO.Path]::GetDirectoryName($_.FileName) -ieq $package })
    Add-Check 'the Visual C++ runtime loads from the package folder' ($modules.Count -eq 2 -and $fromPackage.Count -eq 2) (($modules | ForEach-Object FileName) -join '; ')

    $second = Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -NoNewWindow `
        -RedirectStandardOutput (Join-Path $work 'second.out') -RedirectStandardError (Join-Path $work 'second.err')
    $quick = Wait-Until { $second.HasExited } 5
    Add-Check 'a second start with the same config exits at once' ([bool]$quick -and (Get-Content -LiteralPath (Join-Path $work 'second.err') -Raw) -match 'already running') "exit_code=$(if ($second.HasExited) { $second.ExitCode })"

    $sample = & (Join-Path $PSScriptRoot 'measure.ps1') -ProcessId $process.Id -Seconds 10
    Add-Check 'the packaged build idles quietly' ([bool]$sample.IdleOk) "cpu_ms=$($sample.CpuMs) wakeups_per_s=$($sample.OtherSwitchesPerSec) input_wakeups=$($sample.InputSwitchesPerSec) cursor_moved=$($sample.CursorMoved) private_mb=$($sample.PrivateBytesMB) threads=$($sample.Threads) gdi=$($sample.GdiObjects) user=$($sample.UserObjects)"

    Write-Host '-- shutdown'
    $sink = [TestNative]::FindProcessWindow([uint32]$process.Id, 'RustDock.EventSink', '')
    if ($sink -ne [IntPtr]::Zero) {
        [void][TestNative]::SendWithTimeout($sink, $WM_QUERYENDSESSION, 0, 0x80000000, 5000)
        [void][TestNative]::SendWithTimeout($sink, $WM_ENDSESSION, 1, 0x80000000, 5000)
    }
    $exited = Wait-Until { $process.HasExited } 5
    Add-Check 'the packaged program ends cleanly on a session end' ([bool]$exited -and $process.ExitCode -eq 0) "exit_code=$(if ($process.HasExited) { $process.ExitCode })"
    Add-Check 'the unpacked folder is not left in use' ((@(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($package, [StringComparison]::OrdinalIgnoreCase) })).Count -eq 0)
}
catch {
    Add-Check 'package check' $false "$_"
}
finally {
    if ($null -ne $process -and -not $process.HasExited) { Stop-Process -Id $process.Id -Force }
}

$failed = @($checks | Where-Object Result -eq 'FAIL').Count
Write-Host "checks: $($checks.Count), failed: $failed"
