# GoliDeck のインストーラーを target\installer に作ります。
#
#   powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1
#       -> GoliDeck-Setup-<version>.exe（配布用・既定）
#   powershell -ExecutionPolicy Bypass -File installer\build-installer.ps1 -Personal
#       -> GoliDeck-Setup-<version>-personal.exe（自分の PC 用: スキンと設定を同梱）
#
# 既定では他の人に配れるクリーンなインストーラーを作ります（スキンや設定を含めません）。
# -Personal（または -IncludeSkins / -IncludeSettings）を付けると、この PC の
# %APPDATA%\GoliDeck の skins や config.toml / icons も同梱します。設定にはファイルのパスが、
# RocketDock から取り込んだスキンには各作者の権利が含まれるので、-personal の付いたものは
# 他の人に渡さないでください。
# どちらにも、GoliDeck 本体のライセンス（LICENSE.txt）と使用しているライブラリの
# ライセンス表記（THIRD-PARTY-LICENSES.txt）が入ります。
#
# 必要なもの: Rust（cargo）、Inno Setup 6（winget install JRSoftware.InnoSetup）
param(
    [switch]$Personal,
    [switch]$IncludeSkins,
    [switch]$IncludeSettings,
    [switch]$SkipBuild,
    [string]$DataDir = (Join-Path $env:APPDATA 'GoliDeck'),
    [string]$VerifiedExe,
    [string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot -Parent
. (Join-Path $PSScriptRoot 'package-common.ps1')

$iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
          "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
          "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'Inno Setup 6 が見つかりません（winget install JRSoftware.InnoSetup）。' }

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value

$exePath = Get-GoliDeckPackageExe -Root $root -SkipBuild:$SkipBuild -VerifiedExe $VerifiedExe

# Files that go into the installer.
$out = Join-Path $root 'target\installer'
if ($OutputDirectory) {
    # A verification build must never replace an existing distribution.
    $out = (New-Item -ItemType Directory -Path $OutputDirectory).FullName
}
$stage = Join-Path $out ("stage-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null
try {
$stagedExe = Join-Path $stage 'GoliDeck.exe'
Copy-Item -LiteralPath $exePath -Destination $stagedExe
Assert-GoliDeckX64 -Path $stagedExe
$licensePath = Join-Path $root 'LICENSE'
if (-not (Test-Path $licensePath)) { throw "LICENSE が見つかりません: $licensePath" }
Copy-Item $licensePath (Join-Path $stage 'LICENSE.txt')

& (Join-Path $PSScriptRoot 'third-party-licenses.ps1') -Out (Join-Path $stage 'THIRD-PARTY-LICENSES.txt')

$withSkins = $Personal -or $IncludeSkins
$withSettings = $Personal -or $IncludeSettings

$defines = @("/DAppVersion=$version", "/DStage=$stage")
$skins = Join-Path $DataDir 'skins'
if ($withSkins -and (Test-Path $skins) -and (Get-ChildItem $skins -Directory)) {
    Copy-Item $skins (Join-Path $stage 'skins') -Recurse
    $defines += '/DWithSkins'
    "スキン: $((Get-ChildItem $skins -Directory).Name -join ', ')"
}
$config = Join-Path $DataDir 'config.toml'
if ($withSettings -and (Test-Path $config)) {
    $settings = New-Item -ItemType Directory (Join-Path $stage 'settings')
    Copy-Item $config $settings
    $icons = Join-Path $DataDir 'icons'
    if (Test-Path $icons) { Copy-Item $icons (Join-Path $settings 'icons') -Recurse }
    $defines += '/DWithSettings'
    "設定: $config（アイコン $(@(Get-ChildItem (Join-Path $settings 'icons') -File -Recurse -ErrorAction SilentlyContinue).Count) 個）"
}

# Wizard pictures: the icon on white (small, top right) and on a gold gradient (large, left).
$icon = [System.Drawing.Image]::FromFile((Join-Path $root 'assets\golideck-256.png'))
function Save-Picture([int]$w, [int]$h, [int]$iconSize, [bool]$gradient, [string]$name) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = 'HighQualityBicubic'; $g.SmoothingMode = 'HighQuality'; $g.PixelOffsetMode = 'HighQuality'
    if ($gradient) {
        $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
            (New-Object System.Drawing.Rectangle(0, 0, $w, $h)),
            [System.Drawing.Color]::FromArgb(255, 252, 236), [System.Drawing.Color]::FromArgb(246, 196, 64), 90.0)
        $g.FillRectangle($brush, 0, 0, $w, $h); $brush.Dispose()
    } else {
        $g.Clear([System.Drawing.Color]::White)
    }
    $x = [int](($w - $iconSize) / 2); $y = [int](($h - $iconSize) / 2)
    $g.DrawImage($icon, $x, $y, $iconSize, $iconSize)
    $g.Dispose()
    $bmp.Save((Join-Path $stage $name), [System.Drawing.Imaging.ImageFormat]::Bmp); $bmp.Dispose()
}
Save-Picture 55 55 52 $false 'wizard-small-55.bmp'
Save-Picture 110 110 104 $false 'wizard-small-110.bmp'
Save-Picture 164 314 128 $true 'wizard-164.bmp'
Save-Picture 328 628 256 $true 'wizard-328.bmp'
$icon.Dispose()

if (!$withSkins -and !$withSettings) {
    $expected = @('GoliDeck.exe','LICENSE.txt','THIRD-PARTY-LICENSES.txt',
        'wizard-small-55.bmp','wizard-small-110.bmp','wizard-164.bmp','wizard-328.bmp')
    $entries = @(Get-ChildItem -LiteralPath $stage -Force)
    if ((Compare-Object $expected $entries.Name -CaseSensitive) -or
        ($entries | Where-Object { $_.PSIsContainer -or !$_.Length }) -or
        (Get-FileHash -LiteralPath $stagedExe).Hash -cne (Get-FileHash -LiteralPath $exePath).Hash) {
        throw 'Unexpected installer staging contents or changed executable.'
    }
}

# Installers carrying this PC's skins or settings get their own name, so they are not
# handed out by mistake.
$suffix = if ($defines -match 'WithSkins|WithSettings') { '-personal' } else { '' }
if ($suffix) { $defines += "/DOutputSuffix=$suffix" }
"種類: $(if ($suffix) { '個人用（スキンや設定を同梱）' } else { '配布用（スキンや設定なし）' })"

# ISCC writes resources into the new setup file; a virus scanner looking at that file at the
# same moment makes it fail ("EndUpdateResource failed"). Try again a couple of times.
$setup = Join-Path $out "GoliDeck-Setup-$version$suffix.exe"
if (Test-Path -LiteralPath "$setup.sha256") { Remove-Item -LiteralPath "$setup.sha256" -Force }
for ($try = 1; $try -le 3; $try++) {
    & $iscc /Q "/O$out" @defines (Join-Path $PSScriptRoot 'golideck.iss')
    if ($LASTEXITCODE -eq 0) { break }
    if ($try -eq 3) { throw "ISCC failed ($LASTEXITCODE)" }
    Start-Sleep -Seconds 3
}
Write-GoliDeckChecksums -Package $setup -StagedExe $stagedExe
"できました: $setup（$('{0:N1}' -f ((Get-Item $setup).Length / 1MB)) MB）"
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
