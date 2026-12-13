# GoliDeck.exe に組み込まれるライブラリ（Rust のクレート）のライセンス表記を 1 つのテキストにまとめます。
#
#   powershell -ExecutionPolicy Bypass -File installer\third-party-licenses.ps1 -Out THIRD-PARTY-LICENSES.txt
#
# 各クレートに同梱されたライセンス文（著作権表示を含む）をそのまま収録します。
# Apache License 2.0 の全文は長いので末尾に 1 回だけ載せます。
param([Parameter(Mandatory)][string]$Out)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

# Crates linked into the Windows build (normal dependencies only: build tools are not shipped).
Push-Location $root
try {
    $lines = cargo tree --locked --target x86_64-pc-windows-msvc -e normal --prefix none --format '{p}|{l}|{r}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed' }
} finally { Pop-Location }

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$registrySrc = Join-Path $cargoHome 'registry\src'
$registry = if (Test-Path $registrySrc) { @(Get-ChildItem $registrySrc -Directory) } else { @() }
$crates = [ordered]@{}
foreach ($line in $lines) {
    $parts = ($line -replace ' \(\*\)$', '') -split '\|'
    if ($parts[0] -notmatch '^(\S+) v(\S+)$') { continue }   # skips GoliDeck itself ("... (C:\...)")
    $key = "$($Matches[1]) $($Matches[2])"
    if ($crates.Contains($key)) { continue }
    $dir = $registry | ForEach-Object { Join-Path $_.FullName "$($Matches[1])-$($Matches[2])" } |
        Where-Object { Test-Path $_ } | Select-Object -First 1
    $crates[$key] = [pscustomobject]@{ Name = $key; License = $parts[1]; Repo = $parts[2]; Dir = $dir }
}

$mitText = @'
MIT License

Copyright (c) {0}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
'@

function Test-Apache([string]$text) { $text -match 'Apache License' -and $text -match 'Version 2\.0' -and $text.Length -gt 5000 }
function Test-Gpl([string]$text) { $text -match 'GNU GENERAL PUBLIC LICENSE' }

$sb = New-Object System.Text.StringBuilder
$apache = $null
[void]$sb.AppendLine('GoliDeck が使用しているライブラリのライセンス')
[void]$sb.AppendLine('Third-party software licenses of GoliDeck')
[void]$sb.AppendLine('')
[void]$sb.AppendLine('GoliDeck.exe には以下のオープンソースのライブラリが組み込まれています。')
[void]$sb.AppendLine('複数のライセンスから選べるもの（"OR"）は、そのいずれかの条件で使用しています。')
[void]$sb.AppendLine('')
foreach ($c in $crates.Values) {
    [void]$sb.AppendLine(('=' * 78))
    [void]$sb.AppendLine("$($c.Name)  —  $($c.License)")
    if ($c.Repo) { [void]$sb.AppendLine($c.Repo) }
    [void]$sb.AppendLine(('=' * 78))
    $files = @()
    if ($c.Dir) {
        # License files at the top of the crate, and font licenses further down (epaint_default_fonts).
        $files = @(Get-ChildItem $c.Dir -File | Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)' })
        $files += @(Get-ChildItem $c.Dir -File -Recurse -Depth 3 | Where-Object { $_.DirectoryName -ne $c.Dir -and $_.Name -match '(OFL|UFL|LICEN[CS]E)' })
    }
    $written = 0
    foreach ($f in $files | Sort-Object FullName -Unique) {
        $text = [IO.File]::ReadAllText($f.FullName).Trim()
        if (Test-Gpl $text) { continue }   # dual-licensed: used under the other license
        if (Test-Apache $text) {
            if (-not $apache) { $apache = $text }
            [void]$sb.AppendLine("[$($f.Name)] Apache License 2.0（全文はこのファイルの末尾）")
            [void]$sb.AppendLine('')
            $written++
            continue
        }
        $rel = $f.FullName.Substring($c.Dir.Length + 1)
        [void]$sb.AppendLine("[$rel]")
        [void]$sb.AppendLine($text)
        [void]$sb.AppendLine('')
        $written++
    }
    if ($written -eq 0) {
        # Some crates (egui, AccessKit, ...) ship no license file: state the license they
        # chose, with the authors from their Cargo.toml as the copyright holders.
        $authors = ''
        $manifest = if ($c.Dir) { Join-Path $c.Dir 'Cargo.toml' }
        if ($manifest -and (Test-Path $manifest)) {
            $m = [regex]::Match([IO.File]::ReadAllText($manifest), '(?ms)^authors\s*=\s*\[(.*?)\]')
            if ($m.Success) {
                $authors = ([regex]::Matches($m.Groups[1].Value, '"([^"]*)"') |
                    ForEach-Object { ($_.Groups[1].Value -replace '\s*<[^>]*>', '').Trim() }) -join ', '
            }
        }
        if (-not $authors) { $authors = "the $($c.Name.Split(' ')[0]) authors" }
        if ($c.License -match 'MIT') {
            [void]$sb.AppendLine('[MIT License（クレートにライセンス文が同梱されていないため、標準の文面を記載）]')
            [void]$sb.AppendLine(($mitText -f $authors))
        } elseif ($c.License -match 'Apache-2\.0') {
            [void]$sb.AppendLine("Copyright $authors")
            [void]$sb.AppendLine('Apache License 2.0（全文はこのファイルの末尾）')
        } else {
            [void]$sb.AppendLine("（クレートにライセンス文が同梱されていません。条件は $($c.License) です。）")
        }
        [void]$sb.AppendLine('')
    }
}
if ($apache) {
    [void]$sb.AppendLine(('=' * 78))
    [void]$sb.AppendLine('Apache License 2.0')
    [void]$sb.AppendLine(('=' * 78))
    [void]$sb.AppendLine($apache)
}
[IO.File]::WriteAllText($Out, ($sb.ToString() -replace "`r?`n", "`r`n"), (New-Object Text.UTF8Encoding($true)))
"ライセンス表記: $($crates.Count) 個のクレート -> $Out"
