# Exercise the public builder and both acceptance and rejection paths in a disposable directory.
param([Parameter(Mandatory)][string]$Exe)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$verify = Join-Path $PSScriptRoot 'verify-portable.ps1'
. "$root/installer/package-common.ps1"

function Assert-Rejected {
    param([string]$Zip, [string]$ReferenceExe, [string]$ExpectedError)
    try {
        & $verify -Zip $Zip -Exe $ReferenceExe
    } catch {
        if ($_.Exception.Message -cne $ExpectedError) { throw }
        Write-Host "Rejected as expected: $ExpectedError"
        return
    }
    throw "Validator unexpectedly accepted a package: $ExpectedError"
}

$temp = Join-Path ([IO.Path]::GetTempPath()) ("golideck-package-" + [guid]::NewGuid())
$null = New-Item -ItemType Directory -Path $temp
try {
    # Synthetic, non-runnable header. No foreign executable is launched.
    $fixture = Join-Path $temp 'release\GoliDeck.exe'
    $null = New-Item -ItemType Directory -Path (Split-Path $fixture -Parent)
    $header = [byte[]]::new(512)
    $header[0] = 0x4d; $header[1] = 0x5a; $header[0x3c] = 0x80
    $header[0x80] = 0x50; $header[0x81] = 0x45
    $header[0x94] = 0xf0; $header[0x96] = 0x02
    $header[0x98] = 0x0b; $header[0x99] = 0x02
    $originalTarget = $env:CARGO_TARGET_DIR
    try {
        $env:CARGO_TARGET_DIR = $temp
        foreach ($machine in 0xaa64, 0x014c) {
            [BitConverter]::GetBytes([uint16]$machine).CopyTo($header, 0x84)
            [IO.File]::WriteAllBytes($fixture, $header)
            foreach ($options in @(@{VerifiedExe = $fixture}, @{SkipBuild = $true})) {
                try {
                    $null = Get-GoliDeckPackageExe -Root $root @options
                    throw "Accepted a non-x64 package input: $machine"
                } catch {
                    if ($_.Exception.Message -cne 'Expected an x64 Windows executable.') { throw }
                }
            }
        }
    } finally { $env:CARGO_TARGET_DIR = $originalTarget }
    $out = Join-Path $temp 'output'
    & "$root/installer/build-portable.ps1" -VerifiedExe $Exe -OutputDirectory $out
    if (Get-ChildItem -LiteralPath $out -Directory) { throw 'Unexpected leftover staging directory.' }
    $packages = @(Get-ChildItem -LiteralPath $out -File -Filter '*.zip')
    if ($packages.Count -ne 1) { throw 'Expected exactly one portable ZIP.' }
    $zip = $packages[0].FullName
    & $verify -Zip $zip -Exe $Exe
    $hashes = @(Get-Content -LiteralPath "$zip.sha256" | Where-Object { $_ -notlike '#*' })
    if ($hashes.Count -ne 2 -or
        $hashes[0] -cne "$((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash)  $($packages[0].Name)" -or
        $hashes[1] -cne "$((Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash)  GoliDeck.exe") {
        throw 'Checksum file does not match the ZIP and the verified executable.'
    }
    Assert-Rejected $zip "$root/LICENSE" 'SHA-256 mismatch: GoliDeck.exe'

    # Modify only the disposable copy; no user configuration is read.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Update)
    try { $null = $archive.CreateEntry('config.toml') } finally { $archive.Dispose() }
    Assert-Rejected $zip $Exe 'Unexpected portable package entry count.'
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
