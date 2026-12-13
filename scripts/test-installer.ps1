#Requires -Version 5.1
# Build only: never run a setup or read a user's profile.
param([Parameter(Mandatory)][string]$Exe)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$temp = Join-Path ([IO.Path]::GetTempPath()) ("golideck-installer-" + [guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $temp
try {
    $out = Join-Path $temp 'packages'
    $dummy = Join-Path $temp 'profile'
    $null = New-Item -ItemType Directory -Path (Join-Path $dummy 'skins\test')
    [IO.File]::WriteAllText((Join-Path $dummy 'config.toml'), 'items = []')
    & "$root/installer/build-installer.ps1" -VerifiedExe $Exe -OutputDirectory $out -DataDir $dummy
    $entries = @(Get-ChildItem -LiteralPath $out -Force)
    $setups = @($entries | Where-Object { !$_.PSIsContainer -and $_.Name -cmatch '^GoliDeck-Setup-\d+\.\d+\.\d+\.exe$' })
    if ($entries.Count -ne 2 -or $setups.Count -ne 1) { throw 'Unexpected installer output.' }
    $file = $setups[0]
    $hashes = @(Get-Content -LiteralPath "$($file.FullName).sha256" | Where-Object { $_ -notlike '#*' })
    if ($hashes.Count -ne 2 -or
        $hashes[0] -cne "$((Get-FileHash -LiteralPath $file.FullName).Hash)  $($file.Name)" -or
        $hashes[1] -cne "$((Get-FileHash -LiteralPath $Exe).Hash)  GoliDeck.exe") {
        throw 'Installer or staged executable hash mismatch.'
    }
    "Installer built: $($file.Length) bytes. Verified package and staging hashes; installation not tested."
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
