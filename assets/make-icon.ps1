# Builds golideck.ico (and golideck-256.png) from the SVG sources.
#
#   powershell -ExecutionPolicy Bypass -File assets\make-icon.ps1
#
# golideck.svg is used from 40 px up, golideck-small.svg (simpler shapes, no shadow)
# below that. The SVGs are rendered by headless Microsoft Edge.
param([string]$Edge = '')

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$here = $PSScriptRoot
if (-not $Edge) {
    $Edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
              "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Edge) { throw 'Microsoft Edge was not found (pass -Edge <path to msedge.exe>).' }

$work = Join-Path ([IO.Path]::GetTempPath()) ('golideck-icon-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $work | Out-Null

# Renders the SVG at each size side by side in one screenshot and cuts the pieces out.
function Render-Sizes([string]$svg, [int[]]$sizes) {
    $uri = ([Uri](Join-Path $here $svg)).AbsoluteUri
    $x = 0; $imgs = ''; $pos = @{}
    foreach ($s in $sizes) {
        $imgs += "<img src='$uri' width='$s' height='$s' style='position:absolute;left:${x}px;top:0'>"
        $pos[$s] = $x; $x += $s + 8
    }
    $name = [IO.Path]::GetFileNameWithoutExtension($svg)
    $html = Join-Path $work "$name.html"
    $shot = Join-Path $work "$name.png"
    Set-Content $html "<!DOCTYPE html><html><body style='margin:0;background:transparent'>$imgs</body></html>" -Encoding UTF8
    $height = ($sizes | Measure-Object -Maximum).Maximum
    $edgeArgs = '--headless=new', '--disable-gpu', '--hide-scrollbars', "--user-data-dir=$(Join-Path $work 'profile')",
            '--force-device-scale-factor=1', '--default-background-color=00000000',
            "--window-size=$x,$height", "--screenshot=$shot", ([Uri]$html).AbsoluteUri
    Start-Process $Edge -ArgumentList $edgeArgs -Wait -WindowStyle Hidden
    if (-not (Test-Path $shot)) { throw "Edge did not render $svg" }
    $sheet = [System.Drawing.Bitmap]::FromFile($shot)
    $out = @{}
    foreach ($s in $sizes) {
        $bmp = $sheet.Clone((New-Object System.Drawing.Rectangle($pos[$s], 0, $s, $s)), [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $ms = New-Object IO.MemoryStream
        $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
        $out[$s] = $ms.ToArray()
        $bmp.Dispose()
    }
    $sheet.Dispose()
    return $out
}

$small = Render-Sizes 'golideck-small.svg' @(16, 20, 24, 32)
$large = Render-Sizes 'golideck.svg' @(40, 48, 64, 96, 128, 256)
$images = @{}
foreach ($k in $small.Keys) { $images[$k] = $small[$k] }
foreach ($k in $large.Keys) { $images[$k] = $large[$k] }

# The page background must have stayed transparent.
$probe = [System.Drawing.Bitmap]::FromStream((New-Object IO.MemoryStream(, $images[256])))
if ($probe.GetPixel(0, 0).A -ne 0) { throw 'the rendered icon has an opaque background' }
$probe.Dispose()

# ICO file: header, one directory entry per image, then the PNG images.
$sizes = $images.Keys | Sort-Object
$ms = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter($ms)
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
foreach ($s in $sizes) {
    $b = if ($s -ge 256) { 0 } else { $s }
    $w.Write([byte]$b); $w.Write([byte]$b); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$images[$s].Length); $w.Write([uint32]$offset)
    $offset += $images[$s].Length
}
foreach ($s in $sizes) { $w.Write($images[$s]) }
$w.Flush()
[IO.File]::WriteAllBytes((Join-Path $here 'golideck.ico'), $ms.ToArray())
[IO.File]::WriteAllBytes((Join-Path $here 'golideck-256.png'), $images[256])
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
"golideck.ico: $($sizes -join ', ') px, $($ms.Length) bytes"
