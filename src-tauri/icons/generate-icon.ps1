# Generates the REDLINE source icon: red brand-mark triangle on dark background,
# with subtle outer glow. Output is a 1024x1024 PNG suitable as input to `tauri icon`.

Add-Type -AssemblyName System.Drawing

$size = 1024
$bmp = New-Object System.Drawing.Bitmap($size, $size)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic

# Dark base (#0a0b10)
$g.Clear([System.Drawing.Color]::FromArgb(255, 10, 11, 16))

# Centered red radial glow behind the triangle
$glowPath = New-Object System.Drawing.Drawing2D.GraphicsPath
$glowSize = 900
$glowOffset = ($size - $glowSize) / 2
$glowPath.AddEllipse($glowOffset, $glowOffset, $glowSize, $glowSize)
$glowBrush = New-Object System.Drawing.Drawing2D.PathGradientBrush($glowPath)
$glowBrush.CenterColor = [System.Drawing.Color]::FromArgb(70, 255, 56, 80)
$glowBrush.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 255, 56, 80))
$glowBrush.CenterPoint = New-Object System.Drawing.PointF(([float]($size / 2)), ([float]($size / 2)))
$g.FillEllipse($glowBrush, $glowOffset, $glowOffset, $glowSize, $glowSize)
$glowBrush.Dispose()
$glowPath.Dispose()

# Triangle geometry — equilateral, centered both axes
# For an equilateral triangle with base 2b: height = b * sqrt(3)
$baseHalf = 340
$triHeight = [int]($baseHalf * 1.732)
$cx = $size / 2
$cy = $size / 2
$top = New-Object System.Drawing.PointF(([float]$cx), ([float]($cy - $triHeight / 2)))
$rightPt = New-Object System.Drawing.PointF(([float]($cx + $baseHalf)), ([float]($cy + $triHeight / 2)))
$leftPt = New-Object System.Drawing.PointF(([float]($cx - $baseHalf)), ([float]($cy + $triHeight / 2)))
$points = @($top, $rightPt, $leftPt)

# Outer glow — multiple expanding semi-transparent triangles for a soft halo
for ($i = 16; $i -ge 1; $i--) {
    $alpha = [int](22 - ($i * 1.2))
    if ($alpha -lt 1) { continue }
    $color = [System.Drawing.Color]::FromArgb($alpha, 255, 56, 80)
    $brush = New-Object System.Drawing.SolidBrush($color)
    $offset = $i * 5
    $glowPoints = @(
        (New-Object System.Drawing.PointF(([float]$cx), ([float]($top.Y - $offset)))),
        (New-Object System.Drawing.PointF(([float]($rightPt.X + $offset * 0.85)), ([float]($rightPt.Y + $offset * 0.5)))),
        (New-Object System.Drawing.PointF(([float]($leftPt.X - $offset * 0.85)), ([float]($leftPt.Y + $offset * 0.5))))
    )
    $g.FillPolygon($brush, $glowPoints)
    $brush.Dispose()
}

# Solid triangle in REDLINE red (#ff3850)
$mainBrush = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::FromArgb(255, 255, 56, 80))
$g.FillPolygon($mainBrush, $points)
$mainBrush.Dispose()

# Save
$out = Join-Path $PSScriptRoot "redline-source.png"
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$g.Dispose()
$bmp.Dispose()

Write-Host "Wrote $out ($size x $size)"
