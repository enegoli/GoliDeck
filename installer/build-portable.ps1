# GoliDeck のポータブル版 ZIP を target\installer に作ります。
#
#   powershell -ExecutionPolicy Bypass -File installer\build-portable.ps1
#       -> target\installer\GoliDeck-<version>-portable-x64.zip
#
# 含まれるファイル:
#   - GoliDeck.exe
#   - portable（空ファイル。これにより設定やキャッシュを exe と同じフォルダに保存します）
#   - LICENSE.txt
#   - THIRD-PARTY-LICENSES.txt
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $SkipBuild) {
    Push-Location $root
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    } finally { Pop-Location }
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$exePath = Join-Path $targetDir 'release\GoliDeck.exe'
if (-not (Test-Path $exePath)) { throw "GoliDeck.exe が見つかりません: $exePath" }

$out = Join-Path $root 'target\installer'
$stage = Join-Path $out 'portable-stage'
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $stage -Force | Out-Null

Copy-Item $exePath $stage
New-Item -ItemType File (Join-Path $stage 'portable') -Force | Out-Null

$licensePath = Join-Path $root 'LICENSE'
if (-not (Test-Path $licensePath)) { throw "LICENSE が見つかりません: $licensePath" }
Copy-Item $licensePath (Join-Path $stage 'LICENSE.txt')

& (Join-Path $PSScriptRoot 'third-party-licenses.ps1') -Out (Join-Path $stage 'THIRD-PARTY-LICENSES.txt')

$zipPath = Join-Path $out "GoliDeck-$version-portable-x64.zip"
Remove-Item $zipPath -Force -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zipPath -CompressionLevel Optimal

"できました: $zipPath（$('{0:N1}' -f ((Get-Item $zipPath).Length / 1MB)) MB）"
