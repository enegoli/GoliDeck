#Requires -Version 5.1
<#
.SYNOPSIS
Preview a GoliDeck backup or restore. Repeat with -Apply to create a NEW directory.
.DESCRIPTION
Close the dock and settings first. Only use trusted, private, stable local folders.
Use absolute drive paths and an existing destination parent. Do not use drive aliases,
sync roots or shared folders. The SHA-256 manifest detects damage, not forgery.
No TOML migration, external path rewriting, executable or portable marker is included.
-ConfigOnly selects config.toml alone. Restore always verifies the entire backup.
.EXAMPLE
.\transfer-profile.ps1 -Mode Backup -Source "$env:APPDATA\GoliDeck" -Destination D:\MyBackup
.EXAMPLE
.\transfer-profile.ps1 -Mode Restore -Source D:\MyBackup -Destination C:\NewProfile -Apply
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory, Position=0)][ValidateSet('Backup','Restore')][string]$Mode,
    [Parameter(Mandatory, Position=1)][string]$Source,
    [Parameter(Mandatory, Position=2)][string]$Destination,
    [switch]$ConfigOnly,
    [switch]$Apply
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$restore = $Mode -eq 'Restore'
$manifestName = 'GoliDeck.sha256'
$utf8 = [Text.UTF8Encoding]::new($false, $true)

function Assert-Stopped {
    if (Get-Process | Where-Object { $_.ProcessName -eq 'GoliDeck' }) {
        throw 'Close both GoliDeck processes (dock and settings) before transferring.'
    }
}

function Assert-Name([string]$Name) {
    # Reject device names, ADS, traversal and ambiguous Win32 normalizations/8.3 aliases.
    if (!$Name -or $Name.IndexOfAny([IO.Path]::GetInvalidFileNameChars()) -ge 0 -or
        $Name -match '[ .]$|~[0-9]+(?:\.|$)|^(?:CON|PRN|AUX|NUL|CONIN\$|CONOUT\$|(?:COM|LPT)[0-9\u00b9\u00b2\u00b3]) *(?:\.|$)') {
        throw "Invalid path component: $Name"
    }
}

function Assert-Local([IO.FileAttributes]$Attributes, [string]$Path) {
    # REPARSE_POINT, OFFLINE, RECALL_ON_OPEN, UNPINNED, RECALL_ON_DATA_ACCESS.
    if ([int]$Attributes -band 0x541400) { throw "Refusing reparse or offline path: $Path" }
}

function Assert-DirectoryPath([string]$Path, [switch]$New) {
    if ($Path -notmatch '^[a-z]:\\.' -or $Path.Length -gt 247) {
        throw "Expected an absolute local folder path (not a drive root): $Path"
    }
    $drive = [IO.DriveInfo]::new($Path.Substring(0,3))
    if ($drive.DriveType -notin 'Fixed','Removable') { throw "Not a local drive path: $Path" }
    $current = $Path.Substring(0,3)
    Assert-Local ([IO.File]::GetAttributes($current)) $current
    $parts = $Path.Substring(3).Split('\')
    foreach ($part in $parts) { Assert-Name $part }
    $count = $parts.Length - [int]$New.IsPresent
    for ($i = 0; $i -lt $count; ++$i) {
        $current = [IO.Path]::Combine($current, $parts[$i])
        $attrs = [IO.File]::GetAttributes($current)
        Assert-Local $attrs $current
        if (!($attrs -band [IO.FileAttributes]::Directory)) { throw "Not a directory: $current" }
    }
}

function Assert-Absent([string]$Path) {
    try { $null = [IO.File]::GetAttributes($Path) }
    catch [IO.FileNotFoundException] { return }
    throw "Destination already exists: $Path"
}

function Read-Tree([string]$Relative, [int]$Depth) {
    if ($Depth -gt 8) { throw 'Folder depth limit exceeded (8).' }
    $dir = [IO.DirectoryInfo]::new([IO.Path]::Combine($Source, $Relative))
    foreach ($entry in $dir.EnumerateFileSystemInfos()) {
        $name = $entry.Name
        $path = [IO.Path]::Combine($Relative, $name)
        $folder = $entry -is [IO.DirectoryInfo]
        if ($restore -and $path.Equals($manifestName) -and !$folder) {
            Assert-Local $entry.Attributes $path
            $plan.Manifest = $entry
            continue
        }
        if (++$plan.Visited -gt 4096) { throw 'Entry limit exceeded (4096).' }
        if (!$Depth) {
            $selected = $name -eq 'config.toml' -or
                (($restore -or !$ConfigOnly) -and $name -in 'iconlib.toml','notes.toml','icons','skins','shortcuts')
            if ($selected -and $folder -ne ($name -in 'icons','skins','shortcuts')) { throw "Wrong file type: $path" }
        } elseif ($Relative -eq 'shortcuts') {
            # Only GoliDeck's flat, generated filenames. Never follow an imported shortcut.
            $selected = !$folder -and $name -cmatch '^import-[a-f0-9]{16}-(?:[0-9]|[1-5][0-9]|6[0-3])\.(?:lnk|url)$'
        } elseif ($folder) {
            $selected = $name -notin 'cache','history','logs','log'
        } else {
            $selected = $name -ne 'desktop.ini' -and
                $entry.Extension -in '.png','.ico','.svg','.jpg','.jpeg','.bmp','.gif','.tif','.tiff','.ini'
        }
        if (!$selected) {
            if ($restore) { throw "Unexpected backup entry: $path" }
            continue
        }
        Assert-Name $name
        Assert-Local $entry.Attributes $path
        if ($folder) {
            Read-Tree $path ($Depth + 1)
            continue
        }
        if (!$entry.Length) { throw "Empty file: $path" }
        $plan.Bytes += $entry.Length
        if ($entry.Length -gt 64MB -or $plan.Bytes -gt 256MB) {
            throw 'Size limit exceeded (64 MiB per file, 256 MiB total).'
        }
        $plan.Files.Add($path, $entry.Length)
    }
}

function Open-Source([string]$Path) {
    $full = [IO.Path]::Combine($Source, $Path)
    Assert-Local ([IO.File]::GetAttributes($full)) $full
    $stream = [IO.File]::OpenRead($full)
    if ($stream.Length -ne $plan.Files[$Path]) {
        $stream.Dispose()
        throw "Source changed: $Path"
    }
    return $stream
}

# Preserve the Windows download warning across transfers. Refuse other streams
# rather than silently dropping them or copying data outside the manifest.
function Get-ZoneDigest([string]$File) {
    $streams = @(Get-Item -LiteralPath $File -Force -Stream '*' | Where-Object { $_.Stream -ne ':$DATA' })
    if (!$streams.Count) { return '' }
    if ($streams.Count -ne 1 -or $streams[0].Stream -ne 'Zone.Identifier' -or $streams[0].Length -gt 64KB) {
        throw "Unsupported shortcut streams: $File"
    }
    $options = if ($PSVersionTable.PSVersion.Major -ge 6) { @{AsByteStream=$true} } else { @{Encoding='Byte'} }
    [byte[]]$zone = Get-Content -LiteralPath $File -Stream Zone.Identifier -ReadCount 0 @options
    if (!$zone) { throw "Empty shortcut zone information: $File" }
    $hash = [Security.Cryptography.SHA256]::Create()
    try { return ':' + [BitConverter]::ToString($hash.ComputeHash($zone)).Replace('-','') }
    finally { $hash.Dispose() }
}

function Get-Digest([string]$Path) {
    $stream = Open-Source $Path
    try {
        if ($Path -in 'config.toml','iconlib.toml','notes.toml') {
            $reader = [IO.StreamReader]::new($stream, $utf8, $false, 4096, $true)
            try { $text = $reader.ReadToEnd().TrimStart([char]0xfeff) }
            catch { throw "Invalid UTF-8: $Path" }
            finally { $reader.Dispose() }
            if ([string]::IsNullOrWhiteSpace($text) -or $text.Contains([char]0)) {
                throw "Empty or invalid TOML text: $Path"
            }
            $stream.Position = 0
        }
        $digest = (Get-FileHash -Algorithm SHA256 -InputStream $stream).Hash
        if ($Path -like 'shortcuts\*') { $digest += Get-ZoneDigest $stream.Name }
        return $digest
    } finally { $stream.Dispose() }
}

function Copy-Verified([string]$Path) {
    $target = [IO.Path]::Combine($stage, $Path)
    $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($target))
    $inputFile = Open-Source $Path
    try {
        if ($Path -like 'shortcuts\*') {
            [IO.File]::Copy($inputFile.Name, $target, $false)
            $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $target).Hash + (Get-ZoneDigest $target)
            if ($digest -cne $hashes[$Path]) { throw "Shortcut copy verification failed: $Path" }
            return
        }
        $outputFile = [IO.File]::Open($target, 'CreateNew', 'ReadWrite', 'None')
        try {
            $inputFile.CopyTo($outputFile)
            $outputFile.Flush($true)
            $outputFile.Position = 0
            if ((Get-FileHash -Algorithm SHA256 -InputStream $outputFile).Hash -cne $hashes[$Path]) {
                throw "Copy verification failed: $Path"
            }
        } finally { $outputFile.Dispose() }
    } finally { $inputFile.Dispose() }
}

function Assert-Manifest([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try {
        if ($stream.Length -ne $utf8.GetByteCount($expected)) { throw 'Wrong manifest length.' }
        $reader = [IO.StreamReader]::new($stream, $utf8, $false)
        try {
            if (!$expected.Equals($reader.ReadToEnd())) { throw 'SHA-256 manifest mismatch.' }
        } finally { $reader.Dispose() }
    } finally { $stream.Dispose() }
}

function Assert-OutputPath([string]$Path) {
    foreach ($base in $Destination, $stage) {
        $target = [IO.Path]::Combine($base, $Path)
        if ($target.Length -gt 259 -or [IO.Path]::GetDirectoryName($target).Length -gt 247) {
            throw "Output path too long: $target"
        }
    }
}

Assert-Stopped
$Source = $Source.Replace('/','\').TrimEnd('\')
$Destination = $Destination.Replace('/','\').TrimEnd('\')
Assert-DirectoryPath $Source
Assert-DirectoryPath $Destination -New
if (($Destination + '\').StartsWith($Source + '\', [StringComparison]::OrdinalIgnoreCase) -or
    ($Source + '\').StartsWith($Destination + '\', [StringComparison]::OrdinalIgnoreCase)) {
    throw 'Source and destination must be separate, not nested.'
}
Assert-Absent $Destination
$parent = [IO.Path]::GetDirectoryName($Destination)
$stage = [IO.Path]::Combine($parent, ".gd-$([guid]::NewGuid().ToString('N'))")
$plan = @{
    Files = [Collections.Generic.SortedDictionary[string,long]]::new([StringComparer]::OrdinalIgnoreCase)
    Bytes = 0L; Visited = 0; Manifest = $null
}
Read-Tree '' 0
if (!$plan.Files.ContainsKey('config.toml')) { throw 'Missing required config.toml.' }

# Derive paths ONLY from the allowlisted tree. Never parse a path from the manifest.
$hashes = @{}
$catalog = [Text.StringBuilder]::new("GoliDeck profile v1`r`n")
$selectedBytes = 0L
foreach ($path in $plan.Files.Keys) {
    $hash = Get-Digest $path
    $null = $catalog.Append("$hash  $path`r`n")
    if ($ConfigOnly -and $path -ne 'config.toml') { continue }
    Assert-OutputPath $path
    $hashes[$path] = $hash
    $selectedBytes += $plan.Files[$path]
}
$expected = $catalog.ToString()
if ($restore) {
    if (!$plan.Manifest) { throw 'Missing SHA-256 manifest.' }
    Assert-Manifest $plan.Manifest.FullName
} else {
    Assert-OutputPath $manifestName
}

"${Mode}: $Source -> $Destination ($($hashes.Count) files, $selectedBytes bytes)"
foreach ($path in $plan.Files.Keys) { if ($hashes.ContainsKey($path)) { "  $path" } }
if (!$Apply) { 'Preview only. Repeat with -Apply to create the destination.'; return }

$null = New-Item -Path $stage -ItemType Directory
try {
    foreach ($path in $hashes.Keys) { Copy-Verified $path }
    if (!$restore) {
        $catalogPath = [IO.Path]::Combine($stage, $manifestName)
        $stream = [IO.File]::Open($catalogPath, 'CreateNew', 'Write', 'None')
        try {
            $data = $utf8.GetBytes($expected)
            $stream.Write($data, 0, $data.Length)
            $stream.Flush($true)
        } finally { $stream.Dispose() }
        Assert-Manifest $catalogPath
    }
    Assert-Stopped
    # Directory.Move is a same-parent rename and never merges or replaces a destination.
    [IO.Directory]::Move($stage, $Destination)
    $stage = $null
} finally {
    if ($stage) { [IO.Directory]::Delete($stage, $true) }
}
"Created: $Destination"
