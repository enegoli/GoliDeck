# Verify the archive itself, without extracting or launching it.
param(
    [Parameter(Mandatory)][string]$Zip,
    [Parameter(Mandatory)][string]$Exe
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$root = Split-Path $PSScriptRoot -Parent
. "$root/installer/package-common.ps1"
$version = (Select-String -LiteralPath "$root/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches[0].Groups[1].Value
$file = Get-Item -LiteralPath $Zip
if ($file.Name -cne "GoliDeck-$version-portable-x64.zip") { throw 'Unexpected portable package version or name.' }

function Assert-DependencyNotices {
    param($Entry)
    # Compare the printed name/version headings against the locked Windows dependency tree.
    $tree = cargo tree --locked --manifest-path "$root/Cargo.toml" --target x86_64-pc-windows-msvc -e normal --prefix none --format '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'Could not list Windows dependencies.' }
    $missing = [Collections.Generic.HashSet[string]]::new()
    foreach ($line in $tree) {
        if ($line -match '^(\S+) v(\S+)(?: \(\*\))?$') {
            $null = $missing.Add("$($Matches[1]) $($Matches[2])")
        }
    }
    if (!$missing.Count) { throw 'No Windows dependencies found.' }
    $reader = [IO.StreamReader]::new($Entry.Open())
    try {
        while ($null -ne ($line = $reader.ReadLine())) {
            if ($line -match '^(\S+ \S+)  \u2014  ') { $null = $missing.Remove($Matches[1]) }
        }
    } finally { $reader.Dispose() }
    if ($missing.Count) { throw "Missing dependency notices: $($missing -join ', ')" }
}

$expected = @('GoliDeck.exe', 'LICENSE.txt', 'THIRD-PARTY-LICENSES.txt', 'portable')
$archive = [IO.Compression.ZipFile]::OpenRead($file.FullName)
try {
    if ($archive.Entries.Count -ne $expected.Count) { throw 'Unexpected portable package entry count.' }
    foreach ($name in $expected) {
        $entry = $archive.GetEntry($name)
        if (!$entry) { throw "Missing package entry: $name" }
        if ($name -eq 'portable') {
            if ($entry.Length -ne 0) { throw 'The portable marker must be empty.' }
            continue
        }
        if ($entry.Length -eq 0) { throw "Empty package entry: $name" }
        if ($name -eq 'THIRD-PARTY-LICENSES.txt') {
            Assert-DependencyNotices $entry
            continue
        }
        $source = if ($name -eq 'GoliDeck.exe') { $Exe } else { Join-Path $root 'LICENSE' }
        $stream = $entry.Open()
        try { $hash = (Get-FileHash -Algorithm SHA256 -InputStream $stream).Hash }
        finally { $stream.Dispose() }
        if ($hash -ne (Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash) {
            throw "SHA-256 mismatch: $name"
        }
    }
    Assert-GoliDeckX64 -Path $Exe
    Write-Host "Verified $($file.Name): exact file set, marker, notices, x64 executable and license."
} finally {
    $archive.Dispose()
}
