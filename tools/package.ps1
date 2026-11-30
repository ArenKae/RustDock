[CmdletBinding()]
param(
    [string] $OutputDirectory = (Join-Path $PSScriptRoot '..\dist'),
    [switch] $SkipBuild,
    [switch] $WithoutRuntime
)

$ErrorActionPreference = 'Stop'

$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$FALLBACK_RUNTIME = 'msvcp140.dll', 'vcruntime140.dll'
$RUNTIME_PATTERN = '^(msvcp|vcruntime|concrt|vccorlib)\d+(_\d+)?\.dll$'

function Get-PackageVersion {
    $manifest = Get-Content -LiteralPath (Join-Path $repo 'Cargo.toml') -Raw
    if ($manifest -notmatch '(?ms)^\[package\].*?^version\s*=\s*"([^"]+)"') {
        throw 'no package version found in Cargo.toml'
    }
    $Matches[1]
}

function Get-VisualStudioRoot {
    $installer = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $installer) {
        $root = & $installer -latest -products * -property installationPath
        if ($root) { return $root }
    }
    $null
}

function Find-Dumpbin([string] $Root) {
    if (-not $Root) { return $null }
    Get-ChildItem -Path (Join-Path $Root 'VC\Tools\MSVC') -Recurse -Filter dumpbin.exe -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match 'Hostx64\\x64' } |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}

function Find-RuntimeDirectory([string] $Root) {
    if (-not $Root) { return $null }
    Get-ChildItem -Path (Join-Path $Root 'VC\Redist\MSVC') -Recurse -Directory -Filter 'Microsoft.VC*.CRT' -ErrorAction SilentlyContinue |
        Where-Object { $_.FullName -match '\\x64\\' -and $_.FullName -notmatch 'onecore|debug' } |
        Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
}

function Get-RuntimeNames([string] $Exe, [string] $Dumpbin) {
    if (-not $Dumpbin) { return $FALLBACK_RUNTIME }
    $names = & $Dumpbin /dependents $Exe | ForEach-Object { $_.Trim().ToLowerInvariant() } |
        Where-Object { $_ -match $RUNTIME_PATTERN } | Sort-Object -Unique
    if ($names) { $names } else { $FALLBACK_RUNTIME }
}

function Get-Subsystem([string] $Exe) {
    $bytes = [IO.File]::ReadAllBytes($Exe)
    $header = [BitConverter]::ToInt32($bytes, 0x3C)
    [BitConverter]::ToUInt16($bytes, $header + 24 + 68)
}

$version = Get-PackageVersion
$name = "RustDock-$version-x64"

if (-not $SkipBuild) {
    Push-Location $repo
    try {
        Write-Host '> cargo build --release -p rustdock --locked'
        & cargo build --release -p rustdock --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
    }
    finally { Pop-Location }
}

$exe = Join-Path $repo 'target\release\rustdock.exe'
if (-not (Test-Path $exe)) { throw "$exe not found; build the release first" }
$fileVersion = (Get-Item $exe).VersionInfo.FileVersion
if ($fileVersion -ne $version) { throw "rustdock.exe says version $fileVersion but Cargo.toml says $version" }
if ((Get-Subsystem $exe) -ne 2) { throw 'rustdock.exe is not a GUI-subsystem program; the release build must hide the console' }

$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$stage = Join-Path $OutputDirectory $name
$zip = Join-Path $OutputDirectory "$name.zip"
foreach ($old in $stage, $zip, "$zip.sha256") {
    if (Test-Path -LiteralPath $old) { Remove-Item -LiteralPath $old -Recurse -Force }
}
New-Item -ItemType Directory -Path $stage | Out-Null

Copy-Item -LiteralPath $exe -Destination $stage
$readme = (Get-Content -LiteralPath (Join-Path $repo 'res\package-readme.txt') -Raw).Replace('{version}', $version)
[IO.File]::WriteAllText((Join-Path $stage 'README.txt'), $readme.Replace("`r`n", "`n").Replace("`n", "`r`n"))

$runtime = @()
if (-not $WithoutRuntime) {
    $root = Get-VisualStudioRoot
    $directory = Find-RuntimeDirectory $root
    if (-not $directory) {
        throw 'the Visual C++ runtime DLLs were not found; install the Visual Studio Build Tools, or pass -WithoutRuntime to package without them'
    }
    $runtime = @(Get-RuntimeNames $exe (Find-Dumpbin $root))
    foreach ($dll in $runtime) {
        $source = Join-Path $directory $dll
        if (-not (Test-Path $source)) { throw "$dll is not in $directory" }
        Copy-Item -LiteralPath $source -Destination $stage
    }
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip, [IO.Compression.CompressionLevel]::Optimal, $true)
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$zip.sha256", "$hash *$name.zip`n")
Remove-Item -LiteralPath $stage -Recurse -Force

Write-Host ''
Write-Host "package:  $zip"
Write-Host ("size:     {0:N1} MB" -f ((Get-Item $zip).Length / 1MB))
Write-Host "sha256:   $hash"
Write-Host "runtime:  $(if ($runtime) { $runtime -join ', ' } else { 'not included' })"
$archive = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    foreach ($entry in $archive.Entries) { Write-Host ("  {0,10:N0}  {1}" -f $entry.Length, $entry.FullName) }
}
finally { $archive.Dispose() }
