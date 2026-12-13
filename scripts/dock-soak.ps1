#requires -Version 5.1
<#
.SYNOPSIS
Records resource counters for one already running GoliDeck process on Windows.
.DESCRIPTION
Supply the dock PID yourself. The name check cannot distinguish the dock from
settings or verify the binary. No command line, image path or window is read.
Use 24, 72 or 168 hours, or a separate 1-60 second smoke test. Keep the PC
awake. A missed sampling slot or a gap of two full intervals fails the run
and leaves the last observation marked final=0. CPU time and process I/O are
cumulative since process start; elapsed time is measured from the start of
sampling. I/O includes file, network and device operations, not physical disk
activity. Use summarize-soak.ps1 -Path <CSV> to check and compare samples.

Use a new CSV in an existing directory. Rows are flushed as they are written.
On exit of the target or another error the script fails and keeps partial data.
Only a successful run with a final=1 row indicates a completed observation;
this does not by itself establish that the dock is leak-free or responsive.
.EXAMPLE
.\scripts\dock-soak.ps1 -ProcessId 1234 -Hours 24 -OutputPath .\dock-24h.csv
.EXAMPLE
.\scripts\dock-soak.ps1 -ProcessId 1234 -SmokeSeconds 3 -IntervalSeconds 1 -OutputPath .\smoke.csv
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory, ParameterSetName = 'Test')][switch]$TestTiming,
    [Parameter(Mandatory, ParameterSetName = 'Soak')]
    [Parameter(Mandatory, ParameterSetName = 'Smoke')]
    [ValidateRange(1, 2147483647)][int]$ProcessId,
    [Parameter(Mandatory, ParameterSetName = 'Soak')][ValidateSet('24', '72', '168')][string]$Hours,
    [Parameter(Mandatory, ParameterSetName = 'Smoke')][ValidateRange(1, 60)][int]$SmokeSeconds,
    [ValidateRange(1, 3600)][int]$IntervalSeconds = 60,
    [Parameter(Mandatory, ParameterSetName = 'Soak')]
    [Parameter(Mandatory, ParameterSetName = 'Smoke')]
    [ValidatePattern('\.csv$')][string]$OutputPath
)

$ErrorActionPreference = 'Stop'

function Measure-SamplingProgress {
    param([long]$Elapsed, [long]$Previous, [long]$MaxGap, [long]$Samples, [long]$Duration, [long]$Interval)
    # Count zero, each scheduled interval, and the exact end (even for a
    # partial interval). Never turn a late wake-up into several observations.
    $end = $Elapsed -ge $Duration
    $slot = if ($end) { [Math]::Ceiling($Duration / $Interval) } else { [Math]::Floor($Elapsed / $Interval) }
    $missed = [Math]::Max(0L, [long]$slot - $Samples)
    $gap = [Math]::Max($MaxGap, $Elapsed - $Previous)
    $valid = $missed -eq 0 -and $gap -lt 2 * $Interval -and $Elapsed -lt ($Duration + $Interval)
    [pscustomobject]@{ Missed = $missed; MaxGap = $gap; Valid = $valid; Final = $end -and $valid }
}

if ($PSCmdlet.ParameterSetName -eq 'Test') {
    $normal = Measure-SamplingProgress 3007 2010 1010 3 3000 1000
    $partial = Measure-SamplingProgress 3002 2010 2010 2 3000 2000
    $sleep = Measure-SamplingProgress 3600005 60001 60001 2 3600000 60000
    $skipped = Measure-SamplingProgress 3002 1250 1250 2 5000 1000
    $lateEnd = Measure-SamplingProgress 4500 2000 2000 2 2500 2000
    if (!$normal.Final -or $normal.MaxGap -ne 1010 -or !$partial.Final -or
        $sleep.Valid -or $sleep.Final -or $sleep.Missed -ne 58 -or $sleep.MaxGap -ne 3540004 -or
        $skipped.Valid -or $skipped.Missed -ne 1 -or $lateEnd.Final) {
        throw 'Incorrect soak sampling status.'
    }
    Write-Host 'Verified sampling slots, partial intervals, gaps and delayed completion.'
    return
}

$path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputPath)
if ($path.Substring([IO.Path]::GetPathRoot($path).Length).Contains(':')) {
    throw 'Use an ordinary CSV file, not an alternate data stream.'
}
$durationMs = if ($PSCmdlet.ParameterSetName -eq 'Soak') { [int]$Hours * 3600000 } else { $SmokeSeconds * 1000 }
$intervalMs = $IntervalSeconds * 1000

# Process.Handle requests more rights than needed. Keep one query/wait handle
# for the entire run, including both sides of each PID-based counter snapshot.
if (-not ('GoliDeck.DockSoak' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;

namespace GoliDeck {
    public static class DockSoak {
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern SafeProcessHandle OpenProcess(uint access, bool inherit, int pid);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern uint WaitForSingleObject(SafeProcessHandle process, int milliseconds);
        [DllImport("kernel32.dll")]
        private static extern void SetLastError(uint error);
        [DllImport("user32.dll", SetLastError = true)]
        private static extern uint GetGuiResources(SafeProcessHandle process, uint flags);
        [StructLayout(LayoutKind.Sequential)]
        public struct IoCounters {
            public ulong ReadOps, WriteOps, OtherOps;
            public ulong ReadBytes, WriteBytes, OtherBytes;
        }
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetProcessIoCounters(SafeProcessHandle process, out IoCounters counters);

        public static IoCounters ReadIo(SafeProcessHandle process) {
            IoCounters counters;
            if (!GetProcessIoCounters(process, out counters))
                throw new Win32Exception(Marshal.GetLastWin32Error());
            return counters;
        }

        public static SafeProcessHandle Open(int pid) {
            const uint queryLimitedInformation = 0x1000, synchronize = 0x100000;
            var handle = OpenProcess(queryLimitedInformation | synchronize, false, pid);
            if (handle.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error());
            return handle;
        }

        public static void WaitWhileRunning(SafeProcessHandle process, int milliseconds) {
            uint result = WaitForSingleObject(process, milliseconds);
            if (result == 0) throw new InvalidOperationException("The target process exited.");
            if (result != 258) throw new Win32Exception(Marshal.GetLastWin32Error()); // WAIT_TIMEOUT
        }

        public static uint GuiCount(SafeProcessHandle process, uint flags) {
            // On .NET Framework a successful zero can otherwise retain a stale error.
            SetLastError(0);
            uint count = GetGuiResources(process, flags);
            int error = Marshal.GetLastWin32Error();
            if (count == 0 && error != 0) throw new Win32Exception(error);
            return count;
        }
    }
}
'@
}

$target = $stream = $writer = $null
$handle = [GoliDeck.DockSoak]::Open($ProcessId)
try {
    $target = [Diagnostics.Process]::GetProcessById($ProcessId)
    if ($target.ProcessName -ine 'GoliDeck') { throw 'Expected the PID of GoliDeck.exe.' }
    [GoliDeck.DockSoak]::WaitWhileRunning($handle, 0)

    $stream = [IO.File]::Open($path, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read)
    $writer = [IO.StreamWriter]::new($stream, [Text.Encoding]::ASCII)
    $writer.AutoFlush = $true
    $writer.WriteLine('utc,elapsed_ms,cpu_ms,private_bytes,working_set_bytes,handles,threads,gdi_objects,user_objects,' +
        'io_read_ops,io_write_ops,io_other_ops,io_read_bytes,io_write_bytes,io_other_bytes,' +
        'duration_ms,interval_ms,missed_samples,max_gap_ms,final')
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $nextMs = 0
    $previousMs = $maxGapMs = $samples = 0L
    while ($true) {
        $waitMs = [Math]::Max(0L, $nextMs - $clock.ElapsedMilliseconds)
        [GoliDeck.DockSoak]::WaitWhileRunning($handle, $waitMs)
        $elapsed = $clock.ElapsedMilliseconds
        if ($elapsed -lt $nextMs) { continue }

        $target.Refresh()
        $io = [GoliDeck.DockSoak]::ReadIo($handle)
        $counters = @(
            $target.TotalProcessorTime.TotalMilliseconds.ToString('F3', [Globalization.CultureInfo]::InvariantCulture)
            $target.PrivateMemorySize64
            $target.WorkingSet64
            $target.HandleCount
            $target.Threads.Count
            [GoliDeck.DockSoak]::GuiCount($handle, 0)
            [GoliDeck.DockSoak]::GuiCount($handle, 1)
            $io.ReadOps
            $io.WriteOps
            $io.OtherOps
            $io.ReadBytes
            $io.WriteBytes
            $io.OtherBytes
        )
        [GoliDeck.DockSoak]::WaitWhileRunning($handle, 0)
        $elapsed = $clock.ElapsedMilliseconds
        $progress = Measure-SamplingProgress $elapsed $previousMs $maxGapMs $samples $durationMs $intervalMs
        $maxGapMs = $progress.MaxGap
        $row = @([DateTime]::UtcNow.ToString('o'), $elapsed) + $counters +
            @($durationMs, $intervalMs, $progress.Missed, $maxGapMs, [int]$progress.Final)
        $writer.WriteLine(($row -join ','))
        if (!$progress.Valid) {
            throw "Sampling interrupted: missed=$($progress.Missed), max_gap_ms=$maxGapMs. Partial CSV retained."
        }
        if ($progress.Final) { break }

        $previousMs = $elapsed
        $samples++
        $nextMs = [Math]::Min([long]$durationMs, $samples * $intervalMs)
    }
} finally {
    if ($target) { $target.Dispose() }
    $handle.Dispose()
    if ($writer) { $writer.Dispose() } elseif ($stream) { $stream.Dispose() }
}
