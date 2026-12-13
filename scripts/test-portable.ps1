# Exercise the public builder and both acceptance and rejection paths in a disposable directory.
param([Parameter(Mandatory)][string]$Exe)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$verify = Join-Path $PSScriptRoot 'verify-portable.ps1'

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
    $out = Join-Path $temp 'output'
    & "$root/installer/build-portable.ps1" -VerifiedExe $Exe -OutputDirectory $out
    $packages = @(Get-ChildItem -LiteralPath $out -File -Filter '*.zip')
    if ($packages.Count -ne 1) { throw 'Expected exactly one portable ZIP.' }
    $zip = $packages[0].FullName
    & $verify -Zip $zip -Exe $Exe
    Assert-Rejected $zip "$root/LICENSE" 'SHA-256 mismatch: GoliDeck.exe'

    # Modify only the disposable copy; no user configuration is read.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Update)
    try { $null = $archive.CreateEntry('config.toml') } finally { $archive.Dispose() }
    Assert-Rejected $zip $Exe 'Unexpected portable package entry count.'
} finally {
    Remove-Item -LiteralPath $temp -Recurse -Force
}
