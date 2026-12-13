# Requires a local Windows desktop with OpenGL. Only debug builds support --ui-script.
[CmdletBinding()]
param([ValidateRange(1, 2000)][int]$Cycles = 30, [switch]$CheckSampler)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    $build = @(cargo build --locked --bin GoliDeck --message-format=json-render-diagnostics |
        ConvertFrom-Json | Where-Object { $_.target.name -eq 'GoliDeck' -and $_.executable })
    if ($LASTEXITCODE -ne 0 -or $build.Count -ne 1 -or !$build[0].profile.debug_assertions) {
        throw 'Expected one debug GoliDeck build.'
    }
} finally { Pop-Location }

$dir = Join-Path ([IO.Path]::GetTempPath()) ("golideck-settings-" + [guid]::NewGuid())
$app = Join-Path $dir 'GoliDeck.exe'
$config = Join-Path $dir 'config.toml'
$ready = Join-Path $dir 'ready.png'
$narrow = Join-Path $dir 'narrow.png'
$done = Join-Path $dir 'done.png'
$null = New-Item -ItemType Directory -Path $dir
$process = $null
try {
    Copy-Item -LiteralPath $build[0].executable -Destination $app
    [IO.File]::WriteAllText((Join-Path $dir 'portable'), '')
    [IO.File]::WriteAllText($config, 'items = []')
    $before = (Get-FileHash -LiteralPath $config).Hash
    $cycle = @('size 800 600', 'move 400 330', 'scroll -240', 'expect-scroll down',
        'scroll 800', 'expect-scroll top', 'size 1140 760')
    $lastWait = if ($CheckSampler) { 'wait 8000' } else { 'wait 1000' }
    $steps = $cycle * 2 + @('shot ready.png', 'wait 1000') + $cycle * $Cycles +
        @('size 800 600', 'shot narrow.png', 'size 1140 760', 'shot done.png', $lastWait, 'quit')
    [IO.File]::WriteAllLines((Join-Path $dir 'steps.txt'), [string[]]$steps)
    $process = Start-Process -FilePath $app -WorkingDirectory $dir -PassThru `
        -ArgumentList @('--settings', '--page', 'icons', '--ui-script', 'steps.txt')
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $baseline = $null
    $last = $null
    while (-not $process.WaitForExit(500)) {
        if ($timer.Elapsed.TotalSeconds -gt (45 + 5 * $Cycles)) { throw 'Settings did not finish in time.' }
        if (!(Test-Path -LiteralPath $ready)) { continue }
        $process.Refresh()
        if ($process.HasExited) { break }
        if (!$baseline) {
            $baseline = @{ Bytes = $process.PrivateMemorySize64; Handles = $process.HandleCount }
        } elseif (Test-Path -LiteralPath $done) {
            $firstDone = !$last
            $last = @{ Bytes = $process.PrivateMemorySize64; Handles = $process.HandleCount }
            if ($CheckSampler -and $firstDone) {
                # Exercise the actual sampler only against our disposable settings process.
                $csv = Join-Path $dir 'smoke.csv'
                & "$PSScriptRoot/dock-soak.ps1" -ProcessId $process.Id -SmokeSeconds 3 -IntervalSeconds 1 -OutputPath $csv
                $rows = @(Import-Csv -LiteralPath $csv)
                if ($rows.Count -ne 4 -or ($rows.final -join '') -ne '0001' -or
                    ($rows.missed_samples -join '') -ne '0000' -or [long]$rows[-1].max_gap_ms -le 0) {
                    throw 'Unexpected sampler count, gaps or completion status.'
                }
                $summary = & "$PSScriptRoot/summarize-soak.ps1" -Path $csv -PassThru
                if ($summary.Samples -ne 4) { throw 'Unexpected sampler summary.' }
                Write-Host "Sampler: 4 rows, no missed slots, max gap $($rows[-1].max_gap_ms) ms."
                $summary.Metrics | Format-Table -AutoSize | Out-Host
                Write-Host "Sampler CPU (100% = one core): $($summary.CpuAveragePctOneCore)%."
            }
        }
    }
    if ($process.ExitCode -ne 0 -or !$last) {
        if ($process.ExitCode -eq 2) { throw 'Settings script failed a scroll assertion.' }
        throw "Settings did not complete its scripted passes (exit $($process.ExitCode))."
    }
    if ((Get-FileHash -LiteralPath $config).Hash -ne $before) { throw 'Unexpected settings write.' }
    $widths = foreach ($path in $ready, $narrow, $done) {
        $frame = [Drawing.Bitmap]::new($path)
        try { $frame.Width } finally { $frame.Dispose() }
    }
    if ($widths[0] -ne $widths[2] -or $widths[1] -ge $widths[2]) { throw "Resize failed: $widths" }
    $bytes = $last.Bytes - $baseline.Bytes
    $handles = $last.Handles - $baseline.Handles
    Write-Host "Settings: $Cycles cycles; private memory delta $([math]::Round($bytes / 1MB, 1)) MiB; handle delta $handles."
    if ($bytes -gt 128MB -or $handles -gt 128) { throw 'Settings exceeded the post-warmup growth budget.' }
} finally {
    if ($process) {
        if (!$process.HasExited) { $process.Kill(); $process.WaitForExit() }
        $process.Dispose()
    }
    Remove-Item -LiteralPath $dir -Recurse -Force
}
