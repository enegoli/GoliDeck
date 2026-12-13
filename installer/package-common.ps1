# Shared by both package builders. Only -SkipBuild assumes a target layout.
function Assert-GoliDeckX64 {
    param([Parameter(Mandatory)][string]$Path)

    # Check the actual PE target, not the host, Cargo defaults or file name.
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead((Get-Item -LiteralPath $Path).FullName))
    try {
        $invalid = 'Expected an x64 Windows executable.'
        if ($reader.BaseStream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5a4d) { throw $invalid }
        $reader.BaseStream.Position = 0x3c
        $offset = $reader.ReadUInt32()
        if ($offset -lt 64 -or $offset -gt ($reader.BaseStream.Length - 26)) { throw $invalid }
        $reader.BaseStream.Position = $offset
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) { throw $invalid }
        $reader.BaseStream.Position = $offset + 20
        $size = $reader.ReadUInt16()
        $flags = $reader.ReadUInt16()
        # PE32+, executable image, not a DLL.
        if ($size -lt 112 -or ($offset + 24 + $size) -gt $reader.BaseStream.Length -or
            ($flags -band 0x2002) -ne 2 -or $reader.ReadUInt16() -ne 0x20b) { throw $invalid }
    } finally { $reader.Dispose() }
}

function Get-GoliDeckPackageExe {
    param([string]$Root, [switch]$SkipBuild, [string]$VerifiedExe)

    if ($VerifiedExe) {
        $exe = $VerifiedExe
    } elseif ($SkipBuild) {
        $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
        $exe = Join-Path $target 'release\GoliDeck.exe'
    } else {
        # Cargo emits UTF-8 JSON even on Windows with a legacy console code page.
        $encoding = [Console]::OutputEncoding
        Push-Location -LiteralPath $Root
        try {
            [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
            $artifacts = @(cargo build --locked --release --bin GoliDeck --message-format=json-render-diagnostics |
                ConvertFrom-Json | Where-Object {
                    $_.reason -ceq 'compiler-artifact' -and $_.target.name -ceq 'GoliDeck' -and $_.executable
                })
            if ($LASTEXITCODE -ne 0 -or $artifacts.Count -ne 1) {
                throw 'Expected exactly one GoliDeck executable from a successful release build.'
            }
            $exe = $artifacts[0].executable
        } finally {
            Pop-Location
            [Console]::OutputEncoding = $encoding
        }
    }
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw "GoliDeck.exe not found: $exe" }
    if ([IO.Path]::GetExtension($exe) -ine '.exe') { throw 'Expected a Windows executable.' }
    Assert-GoliDeckX64 -Path $exe
    return $exe
}

function Write-GoliDeckChecksums {
    param([string]$Package, [string]$StagedExe)

    # Record only the packaged bytes and names, not build paths or presumed provenance.
    $packageHash = (Get-FileHash -LiteralPath $Package -Algorithm SHA256).Hash
    $exeHash = (Get-FileHash -LiteralPath $StagedExe -Algorithm SHA256).Hash
    @(
        '# Package (SHA-256)'
        "$packageHash  $([IO.Path]::GetFileName($Package))"
        '# Bundled executable (SHA-256)'
        "$exeHash  GoliDeck.exe"
    ) | Set-Content -LiteralPath "$Package.sha256" -Encoding Ascii
    "SHA-256: $Package.sha256"
}
