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
[CmdletBinding(DefaultParameterSetName = 'Package')]
param(
    [Parameter(ParameterSetName = 'Package')][switch]$SkipBuild,
    # Verification jobs must use a fresh directory, never replace an existing package.
    [Parameter(Mandatory, ParameterSetName = 'Verify')][string]$OutputDirectory,
    [Parameter(Mandatory, ParameterSetName = 'Verify')][string]$VerifiedExe
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value

if (-not $SkipBuild -and !$VerifiedExe) {
    Push-Location $root
    try {
        cargo build --locked --release
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
    } finally { Pop-Location }
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$exePath = if ($VerifiedExe) { $VerifiedExe } else { Join-Path $targetDir 'release\GoliDeck.exe' }
if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) { throw "GoliDeck.exe が見つかりません: $exePath" }

$out = if ($OutputDirectory) {
    (New-Item -ItemType Directory -Path $OutputDirectory).FullName
} else {
    Join-Path $root 'target\installer'
}
$stage = Join-Path $out 'portable-stage'
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $stage -Force | Out-Null

Copy-Item -LiteralPath $exePath -Destination (Join-Path $stage 'GoliDeck.exe')
New-Item -ItemType File (Join-Path $stage 'portable') -Force | Out-Null

$licensePath = Join-Path $root 'LICENSE'
if (-not (Test-Path $licensePath)) { throw "LICENSE が見つかりません: $licensePath" }
Copy-Item $licensePath (Join-Path $stage 'LICENSE.txt')

& (Join-Path $PSScriptRoot 'third-party-licenses.ps1') -Out (Join-Path $stage 'THIRD-PARTY-LICENSES.txt')

$zipPath = Join-Path $out "GoliDeck-$version-portable-x64.zip"
Remove-Item $zipPath -Force -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zipPath -CompressionLevel Optimal

"できました: $zipPath（$('{0:N1}' -f ((Get-Item $zipPath).Length / 1MB)) MB）"
