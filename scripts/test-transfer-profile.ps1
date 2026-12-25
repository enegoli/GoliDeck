#Requires -Version 5.1
# Isolated fixtures only. No GoliDeck launch, stop, or real profile lookup.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$tool = Join-Path $PSScriptRoot 'transfer-profile.ps1'
$root = [IO.Path]::Combine([IO.Path]::GetTempPath(), "gd-test-$([guid]::NewGuid().ToString('N'))")
$src = "$root\profile [1]"
$backup = "$root\backup"
$out = "$root\restored"
$new = "$root\unused"
$config = "$src\config.toml"
$manifest = "$backup\GoliDeck.sha256"
$running = $false
$beforePublish = $null

# Simulate process state, including changes while the staging tree exists.
function Get-Process {
    if ($running) { [pscustomobject]@{ ProcessName = 'GoliDeck' } }
    if ($beforePublish -and [IO.Directory]::GetDirectories($root, '.gd-*').Length) {
        & $beforePublish
    }
}

function Assert-True([bool]$Condition, [string]$Message) {
    if (!$Condition) { throw $Message }
}

function Remove-FixtureDirectory([string]$Directory) {
    # A just-deleted child may still be pending deletion on Windows.
    # Retry ERROR_DIR_NOT_EMPTY only. Never suppress a persistent failure.
    for ($attempt = 0; ; $attempt++) {
        try {
            [IO.Directory]::Delete($Directory, $true)
            return
        } catch [IO.IOException] {
            if ($attempt -ge 3 -or ($_.Exception.GetBaseException().HResult -band 0xffff) -ne 145) { throw }
            Start-Sleep -Milliseconds 100
        }
    }
}

function Write-Fixture([string]$Path, [string]$Text = 'fixture') {
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($Path))
    [IO.File]::WriteAllText($Path, $Text)
}

function Assert-Rejected([scriptblock]$Operation, [string]$Expected) {
    $failure = $null
    try { & $Operation }
    catch { $failure = $_.Exception.Message }
    if (!$failure -or $failure -notmatch $Expected) { throw "Expected '$Expected', got '$failure': $Operation" }
    Assert-True (![IO.Directory]::Exists($new)) 'Published an incomplete result.'
    Assert-True (![IO.Directory]::GetDirectories($root, '.gd-*').Length) 'Staging directory leaked.'
}

function Assert-Files([string]$Directory, [string[]]$Names) {
    $actual = [IO.Directory]::GetFiles($Directory, '*', [IO.SearchOption]::AllDirectories)
    Assert-True ($actual.Length -eq $Names.Length) "Unexpected file set in $Directory"
    foreach ($name in $Names) {
        $expected = (Get-FileHash -LiteralPath "$src\$name").Hash
        Assert-True ((Get-FileHash -LiteralPath "$Directory\$name").Hash -ceq $expected) "Changed: $name"
    }
}

$null = New-Item -ItemType Directory -Path $root
try {
    $image = "icons\group [x]\$([char]0x732B).PNG"
    $link = 'shortcuts\import-123456789abcdef0-0.lnk'
    $files = @('config.toml', 'iconlib.toml', 'notes.toml', $image, 'icons\test.ico', 'icons\art.svg',
               $link, 'shortcuts\import-abcdef1234567890-63.url',
               'skins\Blue\background.ini', 'skins\Blue\tile.bmp')
    foreach ($file in $files) { Write-Fixture "$src\$file" }
    Set-Content -LiteralPath "$src\$link" -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
    $original = "# legacy`r`ncustom = 1`r`n"
    Write-Fixture $config $original
    foreach ($file in 'config.toml.previous', 'config.toml.pending', 'config.toml.bak', 'config.toml.bad',
             'shortcuts\original.lnk', 'shortcuts\import-123456789abcdef0-64.url', 'icons\other.url',
             'cache\site.png', 'portable', 'GoliDeck.exe', 'golideck.log', 'icons\bad.exe', 'icons\bad.png.tmp',
             'icons\cache\discard.png', 'skins\Blue\desktop.ini', 'skins\Blue\readme.txt') {
        Write-Fixture "$src\$file"
    }

    & $tool -Mode Backup -Source $src -Destination $backup
    Assert-True (![IO.Directory]::Exists($backup)) 'Backup preview wrote files.'
    & $tool Backup $src $backup -Apply
    Assert-True ([IO.File]::ReadAllText($manifest).Contains((Get-FileHash -LiteralPath $config).Hash)) 'Missing config hash.'
    Assert-True ([IO.Directory]::GetFiles($backup, '*', 'AllDirectories').Length -eq $files.Length + 1) 'Backup included excluded files.'
    & $tool Restore $backup $out
    Assert-True (![IO.Directory]::Exists($out)) 'Restore preview wrote files.'
    & $tool Restore $backup $out -Apply
    Assert-Files $out $files
    Assert-True ((Get-Content -Raw -LiteralPath "$out\$link" -Stream Zone.Identifier) -match 'ZoneId=3') 'Zone was lost.'
    Set-Content -LiteralPath "$backup\$link" -Stream Zone.Identifier -Value 'changed'
    Assert-Rejected { & $tool Restore $backup $new -Apply } 'manifest'
    Set-Content -LiteralPath "$backup\$link" -Stream Zone.Identifier -Value "[ZoneTransfer]`r`nZoneId=3"
    & $tool Backup $src "$root\minimal" -ConfigOnly -Apply
    & $tool Restore "$root\minimal" "$root\plain" -Apply
    Assert-Files "$root\plain" @('config.toml')
    $null = [IO.Directory]::CreateDirectory("$root\[new]")
    & $tool Restore $backup "$root\[new]\filtered" -Apply -ConfigOnly
    Assert-Files "$root\[new]\filtered" @('config.toml')

    $running = $true
    Assert-Rejected { & $tool Backup $src $new -Apply } 'GoliDeck'
    $running = $false
    Assert-Rejected { & $tool Restore $backup $src -Apply } 'exists'
    Assert-Rejected { & $tool Backup $src $backup -Apply } 'exists'
    $null = [IO.Directory]::CreateDirectory("$root\empty")
    Assert-Rejected { & $tool Restore $backup "$root\empty" -Apply } 'exists'
    Assert-Rejected { & $tool Backup $src $manifest -Apply } 'exists'
    Assert-Rejected { & $tool Backup $src "$src\child" -Apply } 'nested'
    Assert-Rejected { & $tool Backup $src "$root\absent\child" -Apply } 'absent'
    foreach ($path in 'relative', '\\invalid\share', '\\?\C:\bad', "$root\..\bad", "$root\con.txt",
                      "$root\bad:stream", "$root\bad.", "$root\bad ", "$root\bad*") {
        Assert-Rejected { & $tool Backup $src $path -Apply } 'path'
    }

    $catalog = [IO.File]::ReadAllBytes($manifest)
    [IO.File]::Delete($manifest)
    Assert-Rejected { & $tool Restore $backup $new -Apply } 'manifest'
    Write-Fixture $manifest ('0' * 64 + "  ..\outside.png`r`n")
    Assert-Rejected { & $tool Restore $backup $new -Apply } 'manifest'
    [IO.File]::WriteAllBytes($manifest, $catalog)
    Write-Fixture "$backup\$image" 'changed'
    Assert-Rejected { & $tool Restore $backup $new -ConfigOnly -Apply } 'manifest'
    [IO.File]::Delete("$backup\$image")
    Assert-Rejected { & $tool Restore $backup $new } 'manifest'
    [IO.File]::Copy("$src\$image", "$backup\$image")
    Write-Fixture "$backup\icons\extra.png"
    Assert-Rejected { & $tool Restore $backup $new -Apply } 'manifest'
    [IO.File]::Delete("$backup\icons\extra.png")
    Write-Fixture "$backup\extra.exe"
    Assert-Rejected { & $tool Restore $backup $new -Apply } 'unexpected'

    $bad = "$root\invalid"
    $null = [IO.Directory]::CreateDirectory($bad)
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'config.toml'
    Write-Fixture "$bad\config.toml" ''
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'empty'
    Write-Fixture "$bad\config.toml" '  '
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'empty'
    [IO.File]::WriteAllBytes("$bad\config.toml", [byte[]](255,255))
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'UTF-8'
    Write-Fixture "$bad\config.toml" $original
    $lock = [IO.File]::Open("$bad\config.toml", 'Open', 'Read', 'None')
    try { Assert-Rejected { & $tool Backup $bad $new -Apply } 'config.toml' }
    finally { $lock.Dispose() }
    $link = "$bad\icons"
    $null = New-Item -ItemType Junction -Path $link -Target $out
    try {
        Assert-Rejected { & $tool Backup $bad $new -Apply } 'reparse'
        Assert-Rejected { & $tool Backup $src "$link\skins\child" -Apply } 'reparse'
        Assert-Rejected { & $tool Backup "$link\skins" $new -Apply } 'reparse'
        & $tool Backup $bad $new -ConfigOnly
    } finally { [IO.Directory]::Delete($link) }
    Assert-Files $out $files
    Write-Fixture "$bad\icons\file.png"
    [IO.File]::SetAttributes("$bad\icons\file.png", [IO.FileAttributes]::Offline)
    try { Assert-Rejected { & $tool Backup $bad $new -Apply } 'offline' }
    finally { [IO.File]::Delete("$bad\icons\file.png") }
    Write-Fixture ("$bad\icons\" + ('d\' * 8) + 'file.png')
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'depth'
    Remove-FixtureDirectory "$bad\icons"

    # Check limits on metadata, before opening or hashing any of the oversized payload.
    $null = [IO.Directory]::CreateDirectory("$bad\icons")
    foreach ($i in 1..5) {
        $stream = [IO.File]::Create("$bad\icons\$i.png")
        try { $stream.SetLength(64MB) } finally { $stream.Dispose() }
    }
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'size limit'
    Remove-FixtureDirectory "$bad\icons"
    foreach ($i in 1..4096) { [IO.File]::Create("$bad\$i.tmp").Dispose() }
    Assert-Rejected { & $tool Backup $bad $new -Apply } 'entry limit'

    # Inject a file collision at copy time, then a same-length source change.
    & {
        function New-Item([string]$Path, [string]$ItemType) {
            Microsoft.PowerShell.Management\New-Item -Path $Path -ItemType $ItemType
            if ($collision) { Write-Fixture "$Path\config.toml" }
            else { Write-Fixture "$src\$image" 'changed' }
        }
        $collision = $true
        Assert-Rejected { & $tool Backup $src $new -Apply } 'config.toml'
        $collision = $false
        Assert-Rejected { & $tool Backup $src $new -Apply } 'Copy verification failed'
    }
    Write-Fixture "$src\$image"
    $beforePublish = { Write-Fixture "$root\race\sentinel" 'untouched' }
    Assert-Rejected { & $tool Backup $src "$root\race" -Apply } '.'
    Assert-True ([IO.File]::ReadAllText("$root\race\sentinel") -ceq 'untouched') 'Overwrote competing destination.'
    $beforePublish = { [pscustomobject]@{ ProcessName = 'GoliDeck' } }
    Assert-Rejected { & $tool Backup $src $new -Apply } 'GoliDeck'
    $beforePublish = $null
    Assert-True ([IO.File]::ReadAllText($config) -ceq $original) 'Modified the original config.'
    Assert-Files $out $files
} finally {
    Remove-FixtureDirectory $root
}
'PASS: profile backup, restore, isolation, integrity, limits and publication races.'
