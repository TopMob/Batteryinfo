using namespace System.Drawing
using namespace System.Drawing.Drawing2D
using namespace System.Drawing.Imaging
using namespace System.IO

# Rebuild the Windows icon from its vector geometry. No external graphics needed.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

function New-VoltIconFrame([int]$Size) {
    # Supersample the same 1000-unit drawing at each destination size.
    $pixels = $Size * 8
    $source = [Bitmap]::new($pixels, $pixels)
    $art = [Graphics]::FromImage($source)
    $tile = [GraphicsPath]::new()
    $gradient = [LinearGradientBrush]::new(
        [Point]::new(0, 0), [Point]::new(1000, 1000),
        [ColorTranslator]::FromHtml('#B184FF'), [ColorTranslator]::FromHtml('#6530E2'))
    $frame = [Bitmap]::new($Size, $Size)
    $surface = [Graphics]::FromImage($frame)
    $edges = [ImageAttributes]::new()
    $stream = [MemoryStream]::new()
    try {
        $art.ScaleTransform($pixels / 1000, $pixels / 1000)
        $art.SmoothingMode = [SmoothingMode]::AntiAlias
        $tile.AddArc(0, 0, 460, 460, 180, 90)
        $tile.AddArc(540, 0, 460, 460, 270, 90)
        $tile.AddArc(540, 540, 460, 460, 0, 90)
        $tile.AddArc(0, 540, 460, 460, 90, 90)
        $tile.CloseFigure()
        $art.FillPath($gradient, $tile)
        $art.FillPolygon([Brushes]::White, [Point[]]@(
            [Point]::new(625, 130), [Point]::new(220, 565), [Point]::new(446, 565),
            [Point]::new(375, 870), [Point]::new(780, 435), [Point]::new(554, 435)
        ))

        $surface.InterpolationMode = [InterpolationMode]::HighQualityBilinear
        $surface.PixelOffsetMode = [PixelOffsetMode]::Half
        $edges.SetWrapMode([WrapMode]::TileFlipXY)
        $surface.DrawImage($source, [Rectangle]::new(0, 0, $Size, $Size),
            0, 0, $pixels, $pixels, [GraphicsUnit]::Pixel, $edges)
        $frame.Save($stream, [ImageFormat]::Png)
        return ,$stream.ToArray()
    }
    finally {
        $stream.Dispose()
        $edges.Dispose()
        $surface.Dispose()
        $frame.Dispose()
        $gradient.Dispose()
        $tile.Dispose()
        $art.Dispose()
        $source.Dispose()
    }
}

$sizes = 16, 20, 24, 32, 48, 64, 128, 256
$frames = foreach ($size in $sizes) { New-VoltIconFrame $size }
$path = Join-Path $PSScriptRoot '..\src\Volt\Volt.ico'
$writer = [BinaryWriter]::new([File]::Create($path))
try {
    # ICONDIR followed by one ICONDIRENTRY per RGBA PNG frame.
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $dimension = [byte]($sizes[$i] % 256)
        $writer.Write($dimension)
        $writer.Write($dimension)
        $writer.Write([uint16]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]32)
        $writer.Write([uint32]$frames[$i].Length)
        $writer.Write([uint32]$offset)
        $offset += $frames[$i].Length
    }
    foreach ($bytes in $frames) { $writer.Write([byte[]]$bytes) }
}
finally { $writer.Dispose() }
