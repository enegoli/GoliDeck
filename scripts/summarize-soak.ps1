#requires -Version 5.1
<#
.SYNOPSIS
Checks and summarizes an unmodified dock-soak.ps1 CSV with process I/O.
.DESCRIPTION
Requires all scheduled samples, no missed slots and exactly one final row.
Delta is last minus first; median and maximum refer to sampled values.
CPU percentages use differences between samples, not time since process start.
100% means one fully occupied core. Process I/O includes network and device
operations and does not measure physical disk activity.

Check the sampler's exit code separately. Completion is not a leak test verdict.
.EXAMPLE
.\scripts\summarize-soak.ps1 -Path .\dock-24h.csv
.EXAMPLE
.\scripts\summarize-soak.ps1 -Path .\smoke.csv -PassThru | ConvertTo-Json -Depth 3
.EXAMPLE
.\scripts\summarize-soak.ps1 -TestSummary
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory, ParameterSetName = 'Summary')][Alias('CsvPath')][string]$Path,
    [Parameter(ParameterSetName = 'Summary')][switch]$PassThru,
    [Parameter(Mandatory, ParameterSetName = 'Test')][switch]$TestSummary
)

$ErrorActionPreference = 'Stop'
$gauges = @('private_bytes', 'working_set_bytes', 'handles', 'threads', 'gdi_objects', 'user_objects')
$io = @('io_read_ops', 'io_write_ops', 'io_other_ops', 'io_read_bytes', 'io_write_bytes', 'io_other_bytes')
$metrics = @('cpu_ms') + $gauges + $io
$cumulative = @('cpu_ms') + $io
$columns = @('utc', 'elapsed_ms') + $metrics + @('duration_ms', 'interval_ms', 'missed_samples', 'max_gap_ms', 'final')
$header = $columns -join ','

function Get-Distribution {
    param([Collections.Generic.List[decimal]]$Values)
    $Values.Sort()
    $mid = $Values.Count -shr 1
    [pscustomobject]@{
        Median = ($Values[$mid] + $Values[$Values.Count - 1 - $mid]) / 2
        Max = $Values[-1]
    }
}

function Measure-Soak {
    param([IO.TextReader]$Reader)
    # The sampler writes a fixed, unquoted ASCII format. Reject extra or
    # missing fields rather than having a CSV importer silently discard them.
    if ($Reader.ReadLine() -cne $header) { throw 'Expected the dock-soak CSV header with process I/O and timing.' }
    $invariant = [Globalization.CultureInfo]::InvariantCulture
    $values = @{}
    foreach ($name in $metrics) { $values[$name] = [Collections.Generic.List[decimal]]::new() }
    $cpuRates = [Collections.Generic.List[decimal]]::new()
    $samples = 0
    $previousMs = $maxGap = 0L
    $complete = $false
    while ($null -ne ($line = $Reader.ReadLine())) {
        $number = $samples + 2
        if ($complete) { throw "Data after final sample at line $number." }
        $fields = $line.Split(',')
        if ($fields.Count -ne $columns.Count) { throw "Wrong number of fields at line $number." }
        $row = @{}
        try {
            $utc = [datetime]::ParseExact($fields[0], 'o', $invariant, [Globalization.DateTimeStyles]::RoundtripKind)
            if ($utc.Kind -ne [DateTimeKind]::Utc) { throw 'Expected UTC.' }
            for ($i = 1; $i -lt $fields.Count; $i++) {
                $key = $columns[$i]
                if ($key -eq 'cpu_ms') {
                    if ($fields[$i] -notmatch '^[0-9]+\.[0-9]{3}$') { throw 'Expected CPU milliseconds.' }
                    $row[$key] = [decimal]::Parse($fields[$i], $invariant)
                } else {
                    # Decimal subtraction also preserves small deltas above 2^53.
                    $row[$key] = [decimal][uint64]::Parse($fields[$i], [Globalization.NumberStyles]::None, $invariant)
                }
            }
        } catch {
            throw "Invalid sample at line ${number}: $_"
        }

        if ($samples -eq 0) {
            $first = $row
            $duration = $row.duration_ms
            $interval = $row.interval_ms
            if ($interval -lt 1000 -or $interval -gt 3600000 -or $interval % 1000 -ne 0 -or
                $duration -lt 1000 -or $duration % 1000 -ne 0 -or
                ($duration -gt 60000 -and $duration -notin 86400000, 259200000, 604800000)) {
                throw 'Invalid sampling duration or interval.'
            }
        } elseif ($row.duration_ms -ne $duration -or $row.interval_ms -ne $interval) {
            throw "Sampling schedule changed at line $number."
        }
        # Reconstruct every slot, including a possible short last interval.
        # Use the monotonic stopwatch rather than wall-clock UTC for deltas.
        $due = [Math]::Min($samples * $interval, $duration)
        $complete = $due -eq $duration
        $gap = [long]$row.elapsed_ms - $previousMs
        $maxGap = [Math]::Max($maxGap, $gap)
        if ($row.missed_samples -ne 0) { throw "Missed samples at line ${number}: $($row.missed_samples)." }
        if ($row.elapsed_ms -lt $due -or $row.elapsed_ms -ge $due + $interval -or
            (!$complete -and $row.elapsed_ms -ge $duration)) {
            throw "Missing or mistimed sample at line ${number}: expected slot starting at $due ms."
        }
        if ($gap -ge 2 * $interval -or ($samples -gt 0 -and $gap -le 0) -or $row.max_gap_ms -ne $maxGap) {
            throw "Invalid gap or inconsistent max_gap_ms at line $number."
        }
        if ($row.final -ne [int]$complete) {
            throw "Expected final=$([int]$complete) at line $number."
        }
        if ($samples -gt 0) {
            foreach ($name in $cumulative) {
                if ($row[$name] -lt $previous[$name]) { throw "Decreasing $name at line $number." }
            }
            $cpuRates.Add(($row.cpu_ms - $previous.cpu_ms) * 100 / $gap)
        }
        foreach ($name in $metrics) { $values[$name].Add($row[$name]) }
        $previous = $row
        $previousMs = [long]$row.elapsed_ms
        $samples++
    }
    if (!$complete) { throw 'Incomplete sampling: expected a final=1 row.' }

    $stats = foreach ($name in $metrics) {
        $distribution = Get-Distribution $values[$name]
        [pscustomobject]@{
            Metric = $name
            First = $first[$name]
            Last = $previous[$name]
            Delta = $previous[$name] - $first[$name]
            Median = $distribution.Median
            Max = $distribution.Max
        }
    }
    $span = $previous.elapsed_ms - $first.elapsed_ms
    $cpu = Get-Distribution $cpuRates
    [pscustomobject]@{
        Samples = $samples
        ObservedMs = $span
        MaxGapMs = $maxGap
        CpuAveragePctOneCore = ($previous.cpu_ms - $first.cpu_ms) * 100 / $span
        CpuIntervalMedianPctOneCore = $cpu.Median
        CpuIntervalMaxPctOneCore = $cpu.Max
        Metrics = $stats
    }
}

if ($PSCmdlet.ParameterSetName -eq 'Test') {
    # Uneven intervals, a nonzero initial timestamp, a falling gauge, CPU
    # above one core and a three-byte change beyond double's exact range.
    $a = '2026-01-01T00:00:00.0100000Z,10,0.125,100,80,8,4,3,1,10,20,3,9007199254740993,120,56,5000,2000,0,10,0'
    $b = '2026-01-01T00:00:02.0100000Z,2010,2500.125,140,160,9,4,2,4,11,22,4,9007199254740994,130,56,5000,2000,0,2000,0'
    $c = '2026-01-01T00:00:04.0100000Z,4010,2600.125,110,90,10,5,2,1,12,25,4,9007199254740995,130,58,5000,2000,0,2000,0'
    $d = '2026-01-01T00:00:05.0100000Z,5010,2850.125,90,130,11,6,3,4,13,27,5,9007199254740996,180,59,5000,2000,0,2000,1'
    $csv = $header, $a, $b, $c, $d -join "`n"
    $result = Measure-Soak ([IO.StringReader]::new($csv))
    $memory = $result.Metrics | Where-Object Metric -eq 'private_bytes'
    $read = $result.Metrics | Where-Object Metric -eq 'io_read_bytes'
    if ($result.Samples -ne 4 -or $result.ObservedMs -ne 5000 -or $result.MaxGapMs -ne 2000 -or
        $result.CpuAveragePctOneCore -ne 57 -or $result.CpuIntervalMedianPctOneCore -ne 25 -or
        $result.CpuIntervalMaxPctOneCore -ne 125 -or $memory.Delta -ne -10 -or
        $memory.Median -ne 105 -or $memory.Max -ne 140 -or $read.Delta -ne 3) {
        throw 'Incorrect synthetic soak statistics.'
    }
    $bad = [ordered]@{
        Header = $csv.Replace('utc,', '')
        Empty = $header
        Truncated = $header, $a, $b, $c -join "`n"
        MissingRow = $header, $a, $c, $d -join "`n"
        Missed = $csv.Replace('2000,0,10,0', '2000,1,10,0')
        ChangedSchedule = $csv.Replace('5000,2000,0,10,0', '5000,3000,0,10,0')
        WrongGap = $csv.Replace('2000,0,10,0', '2000,0,11,0')
        EarlyFinal = $csv.Replace('2000,0,10,0', '2000,0,10,1')
        MissingFinal = $csv.Replace('2000,0,2000,1', '2000,0,2000,0')
        ExtraRow = "$csv`n$d"
        ExtraField = "$csv,0"
        InvalidCpu = $csv.Replace('2500.125', 'NaN')
        DecreasedCpu = $csv.Replace('2600.125', '1.000')
        DecreasedIo = $csv.Replace('9007199254740996', '0')
        EmptyGauge = $csv.Replace(',140,', ',,')
        LateEnd = $csv.Replace(',5010,', ',7000,').Replace('2000,0,2000,1', '2000,0,2990,1')
    }
    foreach ($case in $bad.Keys) {
        try { $null = Measure-Soak ([IO.StringReader]::new($bad[$case])) }
        catch { continue }
        throw "Unexpectedly accepted invalid CSV: $case."
    }
    Write-Host "Verified soak statistics and rejection of $($bad.Count) incomplete or invalid synthetic inputs."
    return
}

$file = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path)
$reader = [IO.File]::OpenText($file)
try { $result = Measure-Soak $reader } finally { $reader.Dispose() }
if ($PassThru) { return $result }
"Complete: $($result.Samples) samples, $($result.ObservedMs) ms between first and last, max gap $($result.MaxGapMs) ms."
'CPU (one core = 100%): average {0:F3}%, interval median {1:F3}%, interval max {2:F3}%.' -f `
    $result.CpuAveragePctOneCore, $result.CpuIntervalMedianPctOneCore, $result.CpuIntervalMaxPctOneCore
'I/O is cumulative process activity, not physical disk traffic.'
$result.Metrics | Format-Table -AutoSize | Out-String -Width 200
