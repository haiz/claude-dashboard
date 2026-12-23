<#
.SYNOPSIS
  Rebuilds apps/windows/app/ui/assets/app-icon.ico from the macOS AppIcon PNGs.
  Run by hand after the macOS icon changes; the .ico is committed.
#>
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$app = Resolve-Path (Join-Path $PSScriptRoot '..\app')
$src = Resolve-Path (Join-Path $PSScriptRoot '..\..\macos\ClaudeDashboard\Assets.xcassets\AppIcon.appiconset')
# Sizes macOS draws are used as they are; the Windows-only ones are scaled from 256.
$native = @{ 16 = 'icon_16x16@1x.png'; 32 = 'icon_32x32@1x.png'; 64 = 'icon_32x32@2x.png'
             128 = 'icon_128x128@1x.png'; 256 = 'icon_256x256@1x.png' }

function Get-IconBitmap([int] $size) {
    $name = if ($native[$size]) { $native[$size] } else { $native[256] }
    $img = [Drawing.Image]::FromFile((Join-Path $src $name))
    $bmp = New-Object Drawing.Bitmap $size, $size, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.CompositingMode = 'SourceCopy'
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $wrap = New-Object Drawing.Imaging.ImageAttributes
    $wrap.SetWrapMode('TileFlipXY')
    $rect = New-Object Drawing.Rectangle 0, 0, $size, $size
    $g.DrawImage($img, $rect, 0, 0, $img.Width, $img.Height, 'Pixel', $wrap)
    $g.Dispose(); $img.Dispose()
    $bmp
}

# 256 is stored as PNG, smaller sizes as 32-bit bitmaps (what every icon reader accepts).
function Get-IconEntry([int] $size) {
    $bmp = Get-IconBitmap $size
    $ms = New-Object IO.MemoryStream
    if ($size -eq 256) {
        $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    } else {
        $w = New-Object IO.BinaryWriter $ms
        $maskStride = [int][Math]::Ceiling($size / 32) * 4
        $w.Write([int]40); $w.Write([int]$size); $w.Write([int]($size * 2))
        $w.Write([int16]1); $w.Write([int16]32); $w.Write([int]0)
        $w.Write([int]($size * $size * 4 + $maskStride * $size))
        1..4 | ForEach-Object { $w.Write([int]0) }
        for ($y = $size - 1; $y -ge 0; $y--) {
            for ($x = 0; $x -lt $size; $x++) { $w.Write([int]$bmp.GetPixel($x, $y).ToArgb()) }
        }
        $w.Write((New-Object byte[] ($maskStride * $size)))
        $w.Flush()
    }
    $bmp.Dispose()
    , $ms.ToArray()
}

$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$entries = @{}
foreach ($s in $sizes) { $entries[$s] = Get-IconEntry $s }

$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $out
$w.Write([int16]0); $w.Write([int16]1); $w.Write([int16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
foreach ($s in $sizes) {
    $dim = [byte]($s % 256)   # 0 means 256
    $w.Write($dim); $w.Write($dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([int16]1); $w.Write([int16]32)
    $w.Write([int]$entries[$s].Length); $w.Write([int]$offset)
    $offset += $entries[$s].Length
}
foreach ($s in $sizes) { $w.Write([byte[]]$entries[$s]) }
$w.Flush()
$dest = Join-Path $app 'ui\assets\app-icon.ico'
[IO.File]::WriteAllBytes($dest, $out.ToArray())
Write-Host "Wrote $dest ($($out.Length) bytes)"
