# Called by security-harness.ps1 -RenderSmoke with the just-audited executable.
param([Parameter(Mandatory)][string]$Exe)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$dir = Join-Path ([IO.Path]::GetTempPath()) ("golideck-render-" + [guid]::NewGuid())
$app = Join-Path $dir 'GoliDeck.exe'
$config = Join-Path $dir 'config.toml'

function Get-FrameHash {
    param([string]$Edge, [string]$Mode, [string]$Hover)
    $name = "$Edge-$Mode-$Hover.png"
    $path = Join-Path $dir $name
    $fixture = @"
[style]
label_mode = "$Mode"
font_family = "Segoe UI"
[[items]]
kind = "settings"
title = "Settings"
"@
    [IO.File]::WriteAllText($config, $fixture)
    # A non-numeric hover argument leaves the pointer outside the dock.
    $process = Start-Process -FilePath $app -WorkingDirectory $dir -PassThru `
        -ArgumentList @('--render-test', $name, $Hover, $Edge)
    try {
        if (-not $process.WaitForExit(15000)) {
            $process.Kill()
            $process.WaitForExit()
            throw "Timed out rendering $name"
        }
        if ($process.ExitCode -ne 0) { throw "Render failed: $name (exit $($process.ExitCode))" }
    } finally {
        $process.Dispose()
    }
    if ([IO.File]::ReadAllText($config) -cne $fixture) { throw "Config changed rendering $name" }
    $image = [Drawing.Bitmap]::new($path)
    try {
        if ($image.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid -or
            $image.Width -lt 2 -or $image.Height -lt 2) {
            throw "Invalid PNG: $name"
        }
    } finally {
        $image.Dispose()
    }
    return (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash
}

$null = New-Item -ItemType Directory -Path $dir
try {
    [IO.File]::WriteAllText((Join-Path $dir 'portable'), '')
    Copy-Item -LiteralPath $Exe -Destination $app
    foreach ($edge in 'top', 'bottom', 'left', 'right') {
        # Compare only frames from this run, at the same DPI and pointer position.
        $hidden = Get-FrameHash $edge never rest
        if ((Get-FrameHash $edge hover rest) -ne $hidden) { throw "$edge`: hover differs from never at rest" }
        if ((Get-FrameHash $edge always rest) -eq $hidden) { throw "$edge`: missing persistent label" }
        if ((Get-FrameHash $edge hover 0.5) -eq (Get-FrameHash $edge never 0.5)) {
            throw "$edge`: missing hover label"
        }
        Write-Host "Verified $edge label states."
    }
} finally {
    Remove-Item -LiteralPath $dir -Recurse -Force
}
