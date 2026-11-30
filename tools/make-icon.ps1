param(
    [string] $Mark = (Join-Path $PSScriptRoot '..\..\Assets\RustDock logo-clean.png'),
    [string] $Name = (Join-Path $PSScriptRoot '..\..\Assets\RustDock logo-text.png'),
    [string] $OutputDirectory = (Join-Path $PSScriptRoot '..\res')
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Path (Join-Path $PSScriptRoot 'ImageOps.cs')

$ICON_SIZES = 16, 24, 32, 48, 64, 128, 256
$PNG_FROM = 64
$ICON_MARGIN = 0.02
$SCALE_STEPS = 1, 1.25, 1.5, 2, 3
$MARK_LOGICAL_SIZE = 40
$WORDMARK_LOGICAL_WIDTH = 104
$DARK_INK_MAX_CHROMA = 60
$DARK_INK_LEVEL = 0xf2

function Read-Pixmap([string] $Path) {
    if (-not (Test-Path -LiteralPath $Path)) { throw "not found: $Path" }
    $loaded = [System.Drawing.Bitmap]::new((Resolve-Path -LiteralPath $Path).Path)
    $bounds = [System.Drawing.Rectangle]::new(0, 0, $loaded.Width, $loaded.Height)
    $bitmap = $loaded.Clone($bounds, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $loaded.Dispose()
    $data = $bitmap.LockBits($bounds, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $bytes = [byte[]]::new($bitmap.Width * $bitmap.Height * 4)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
    $bitmap.UnlockBits($data)
    $pixmap = [Pixmap]::new($bitmap.Width, $bitmap.Height, $bytes)
    $bitmap.Dispose()
    $pixmap
}

function Get-PngBytes($Pixmap) {
    $bitmap = [System.Drawing.Bitmap]::new($Pixmap.Width, $Pixmap.Height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $bounds = [System.Drawing.Rectangle]::new(0, 0, $Pixmap.Width, $Pixmap.Height)
    $data = $bitmap.LockBits($bounds, [System.Drawing.Imaging.ImageLockMode]::WriteOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    [System.Runtime.InteropServices.Marshal]::Copy($Pixmap.Bgra, 0, $data.Scan0, $Pixmap.Bgra.Length)
    $bitmap.UnlockBits($data)
    $stream = [System.IO.MemoryStream]::new()
    $bitmap.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
    , $stream.ToArray()
}

function Save-Png($Pixmap, [string] $FileName) {
    $path = Join-Path $LogoDirectory $FileName
    [System.IO.File]::WriteAllBytes($path, (Get-PngBytes $Pixmap))
    Write-Host ("wrote {0} ({1}x{2}, {3} KB)" -f $path, $Pixmap.Width, $Pixmap.Height, [math]::Round((Get-Item $path).Length / 1KB, 1))
}

$markImage = [ImageOps]::TrimTransparent((Read-Pixmap $Mark))
$nameImage = [ImageOps]::TrimTransparent((Read-Pixmap $Name))

$LogoDirectory = Join-Path $OutputDirectory 'logo'
New-Item -ItemType Directory -Force -Path $LogoDirectory | Out-Null

foreach ($step in $SCALE_STEPS) {
    $markSize = [int][math]::Round($MARK_LOGICAL_SIZE * $step)
    Save-Png ([ImageOps]::Fit($markImage, $markSize, $markSize, 0)) "mark-$markSize.png"

    $wordmarkWidth = [int][math]::Round($WORDMARK_LOGICAL_WIDTH * $step)
    $wordmarkHeight = [int][math]::Round($wordmarkWidth * $nameImage.Height / $nameImage.Width)
    $wordmark = [ImageOps]::Fit($nameImage, $wordmarkWidth, $wordmarkHeight, 0)
    Save-Png $wordmark "wordmark-$wordmarkWidth.png"
    Save-Png ([ImageOps]::LightenInk($wordmark, $DARK_INK_MAX_CHROMA, $DARK_INK_LEVEL, $DARK_INK_LEVEL, $DARK_INK_LEVEL)) "wordmark-dark-$wordmarkWidth.png"
}

$frames = foreach ($size in $ICON_SIZES) {
    $frame = [ImageOps]::Fit($markImage, $size, $size, $ICON_MARGIN)
    $data = if ($size -ge $PNG_FROM) { Get-PngBytes $frame } else { [ImageOps]::ToDib($frame) }
    [pscustomobject]@{ Size = $size; Data = $data }
}

$path = Join-Path $OutputDirectory 'rustdock.ico'
$stream = [System.IO.File]::Create($path)
$writer = [System.IO.BinaryWriter]::new($stream)
$writer.Write([int16]0)
$writer.Write([int16]1)
$writer.Write([int16]$frames.Count)
$offset = 6 + 16 * $frames.Count
foreach ($frame in $frames) {
    $dimension = if ($frame.Size -ge 256) { 0 } else { $frame.Size }
    $writer.Write([byte]$dimension)
    $writer.Write([byte]$dimension)
    $writer.Write([byte]0)
    $writer.Write([byte]0)
    $writer.Write([int16]1)
    $writer.Write([int16]32)
    $writer.Write([int]$frame.Data.Length)
    $writer.Write([int]$offset)
    $offset += $frame.Data.Length
}
foreach ($frame in $frames) {
    $writer.Write([byte[]]$frame.Data)
}
$writer.Dispose()
Write-Host ("wrote {0} ({1} KB, sizes {2})" -f $path, [math]::Round((Get-Item $path).Length / 1KB, 1), ($ICON_SIZES -join ', '))
