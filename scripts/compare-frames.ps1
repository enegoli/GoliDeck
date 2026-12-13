#Requires -Version 5.1
# Compare two trusted local checkouts. No dock, profile or windows are opened.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Baseline,
    [ValidateRange(3, 50)][int]$Rounds = 6
)

$ErrorActionPreference = 'Stop'
$current = Split-Path $PSScriptRoot -Parent
$baselineRoot = (Resolve-Path -LiteralPath $Baseline).ProviderPath
if ($baselineRoot -eq $current) { throw 'Supply a separate baseline checkout.' }
$bench = 'dock::gfx::bench::frame_cost'
$temp = Join-Path ([IO.Path]::GetTempPath()) ('gd-frames-' + [guid]::NewGuid().ToString('N'))

function Build-Test([string]$Root, [string]$Label) {
    $target = Join-Path $temp $Label
    # Worktrees can have the same Cargo package identity and different code.
    $env:CARGO_BUILD_BUILD_DIR = Join-Path $target 'build'
    $manifest = Join-Path $Root 'Cargo.toml'
    $build = @(cargo test --locked --manifest-path $manifest --target-dir $target --release `
        --bin GoliDeck --no-run --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.target.name -eq 'GoliDeck' -and $_.executable })
    if ($LASTEXITCODE -or $build.Count -ne 1 -or !$build[0].profile.test) {
        throw "No unique release test executable for $Label"
    }
    $exe = $build[0].executable
    # Windows PowerShell only waits for this GUI-subsystem exe in a pipeline.
    $tests = @(& $exe --list | Out-String -Stream)
    if ($LASTEXITCODE -or $tests -notcontains "${bench}: test") { throw "Missing benchmark: $Label" }
    Write-Host "$Label $($tests[-1]) SHA-256: $((Get-FileHash -LiteralPath $exe).Hash)"
    return $exe
}

function Measure-Frame([string]$Exe) {
    $output = & $Exe --ignored --exact $bench --nocapture | Out-String -Stream
    if ($LASTEXITCODE -or ($output -join "`n") -notmatch '(?m)^frame cost: ([0-9]+\.[0-9]+) ms$') {
        throw 'Missing frame measurement.'
    }
    return [double]::Parse($Matches[1], [Globalization.CultureInfo]::InvariantCulture)
}

$saved = $env:CARGO_BUILD_BUILD_DIR
$null = New-Item -ItemType Directory -Path $temp
try {
    $before = Build-Test $baselineRoot 'before'
    $after = Build-Test $current 'after'
    if ($before -eq $after) { throw 'Shared test executable.' }
    $null = Measure-Frame $before
    $null = Measure-Frame $after
    for ($i = 1; $i -le $Rounds; $i++) {
        if ($i % 2) {
            $a = Measure-Frame $before
            $b = Measure-Frame $after
        } else {
            $b = Measure-Frame $after
            $a = Measure-Frame $before
        }
        [pscustomobject]@{ Round = $i; BeforeMs = $a; AfterMs = $b }
    }
} finally {
    $env:CARGO_BUILD_BUILD_DIR = $saved
    Remove-Item -LiteralPath $temp -Recurse -Force
}
