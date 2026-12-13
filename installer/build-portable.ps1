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
. (Join-Path $PSScriptRoot 'package-common.ps1')

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value

$exePath = Get-GoliDeckPackageExe -Root $root -SkipBuild:$SkipBuild -VerifiedExe $VerifiedExe

$out = if ($OutputDirectory) {
    (New-Item -ItemType Directory -Path $OutputDirectory).FullName
} else {
    Join-Path $root 'target\installer'
}
$stage = Join-Path $out ("portable-stage-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $stage | Out-Null
try {
    $stagedExe = Join-Path $stage 'GoliDeck.exe'
    Copy-Item -LiteralPath $exePath -Destination $stagedExe
    New-Item -ItemType File (Join-Path $stage 'portable') | Out-Null
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
    & (Join-Path $PSScriptRoot 'third-party-licenses.ps1') -Out (Join-Path $stage 'THIRD-PARTY-LICENSES.txt')

    $zipName = "GoliDeck-$version-portable-x64.zip"
    $candidate = Join-Path $stage $zipName
    $files = @('GoliDeck.exe', 'portable', 'LICENSE.txt', 'THIRD-PARTY-LICENSES.txt') |
        ForEach-Object { Join-Path $stage $_ }
    Compress-Archive -LiteralPath $files -DestinationPath $candidate -CompressionLevel Optimal
    & (Join-Path $root 'scripts\verify-portable.ps1') -Zip $candidate -Exe $exePath

    $zipPath = Join-Path $out $zipName
    if (Test-Path -LiteralPath "$zipPath.sha256") { Remove-Item -LiteralPath "$zipPath.sha256" -Force }
    Move-Item -LiteralPath $candidate -Destination $zipPath -Force
    Write-GoliDeckChecksums -Package $zipPath -StagedExe $stagedExe
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force
}

"できました: $zipPath（$('{0:N1}' -f ((Get-Item $zipPath).Length / 1MB)) MB）"
