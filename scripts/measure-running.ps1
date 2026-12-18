#requires -Version 5.1
<#
.SYNOPSIS
Measures a disposable GoliDeck dock for 30 idle seconds per mode.
.DESCRIPTION
Use a dedicated Windows test account or VM. -IsolatedSession confirms no
other copy will start, including via autostart. The app's single-instance
check opens settings on collision, even when the EXE is portable. Keep the
desktop idle, the pointer away from the dock and the display setup unchanged.
Use the pre-change EXE only with Default: old builds ignore [running].
The sampler CSV is retained in a new temp directory; other test data is removed.
CPU 100% means one core. Optional Private WS and GPU counters bracket the
sampler, not exact sampling slots. GPU time is summed across stable engine
instances (not GPU utilization). Missing counters are null, not zero.
.EXAMPLE
.\scripts\measure-running.ps1 -Exe C:\baseline\GoliDeck.exe -IsolatedSession | ConvertTo-Json -Depth 5
.EXAMPLE
.\scripts\measure-running.ps1 -Exe .\target\release\GoliDeck.exe -Mode All -IsolatedSession | ConvertTo-Json -Depth 5
.EXAMPLE
.\scripts\measure-running.ps1 -Mode All -Preview
#>
[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory, ParameterSetName = 'Measure')][string]$Exe,
    [Parameter(ParameterSetName = 'Measure')][switch]$IsolatedSession,
    [Parameter(Mandatory, ParameterSetName = 'Preview')][switch]$Preview,
    [ValidateSet('Default', 'Indicator', 'Management', 'Both', 'All')][string]$Mode = 'Default'
)

$ErrorActionPreference = 'Stop'

function New-Fixture([string]$Variant) {
    $lines = @('[behavior]', 'toggle_hotkey = ""')
    if ($Variant -ne 'Default') { $lines += '[running]' }
    if ($Variant -in 'Indicator', 'Both') { $lines += 'indicator = true' }
    if ($Variant -in 'Management', 'Both') { $lines += 'management = true' }
    $system = [Environment]::SystemDirectory
    $targets = @(
        (Join-Path ([Environment]::GetFolderPath('Windows')) 'explorer.exe')
        (Join-Path $system 'notepad.exe')
        (Join-Path $system 'cmd.exe')
        (Join-Path $system 'taskmgr.exe')
    )
    foreach ($file in $targets) {
        if ($file -notmatch "^[A-Za-z]:\\[^'%\r\n]+$" -or ![IO.File]::Exists($file)) {
            throw "Expected a local system executable: $file"
        }
        $lines += '[[items]]', 'kind = "shortcut"', "title = '$([IO.Path]::GetFileName($file))'", "target = '$file'"
    }
    $lines -join "`n"
}

function Assert-NoInstance {
    if ([Diagnostics.Process]::GetProcessesByName('GoliDeck').Length) {
        throw 'GoliDeck is already running. Aborting without launching or stopping anything.'
    }
    $mutex = $null
    if ([Threading.Mutex]::TryOpenExisting('GoliDeck.Dock.Instance', [ref]$mutex)) {
        $mutex.Dispose()
        throw 'The GoliDeck dock mutex already exists.'
    }
}

function Get-ExtraCounters([Diagnostics.Process]$Dock) {
    if ($Dock.HasExited) { throw 'Test dock exited before counters were read.' }
    $privateWs = $null
    $engines = @{}
    $gpuStatus = 'unavailable'
    for ($attempt = 1; $attempt -le 3 -and $null -eq $privateWs; $attempt++) {
        try {
            $row = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($Dock.Id)" `
                -Property WorkingSetPrivate -OperationTimeoutSec 15
            if ($null -ne $row.WorkingSetPrivate) { $privateWs = $row.WorkingSetPrivate }
        } catch {
            if ($attempt -eq 3) { Write-Warning "Private WS unavailable: $_" }
        }
    }
    try {
        # WQL LIKE treats '_' as a wildcard, so keep the pid_<id>_ prefix and
        # match the rest in PowerShell.
        $rows = @(Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUEngine `
            -Property Name,RunningTime -OperationTimeoutSec 15 |
            Where-Object { $_.Name -like "pid_$($Dock.Id)_*" })
        foreach ($row in $rows) {
            if ($null -ne $row.RunningTime) { $engines[$row.Name] = [decimal]$row.RunningTime }
        }
        $gpuStatus = if ($engines.Count) { 'sampled' } else { 'no-instances' }
    } catch { Write-Warning "GPU counters unavailable: $_" }
    if ($Dock.HasExited) { throw 'Test dock exited during counter collection.' }
    [pscustomobject]@{ PrivateWs = $privateWs; Engines = $engines; GpuStatus = $gpuStatus }
}

function Get-GpuEngineMs($Before, $After) {
    if (!$Before.Count -or $Before.Count -ne $After.Count) { return }
    $ticks = 0D
    foreach ($name in $Before.Keys) {
        if (!$After.ContainsKey($name) -or $After[$name] -lt $Before[$name]) { return }
        $ticks += $After[$name] - $Before[$name]
    }
    $ticks / 10000
}

function Measure-IdleDock([string]$Variant) {
    Assert-NoInstance
    $dir = Join-Path $outputDir $Variant
    $app = Join-Path $dir 'GoliDeck.exe'
    $config = Join-Path $dir 'config.toml'
    $csv = Join-Path $outputDir "$Variant.csv"
    $dock = $null
    $keep = $false
    $null = New-Item -ItemType Directory -Path $dir
    try {
        [IO.File]::WriteAllText((Join-Path $dir 'portable'), '')
        [IO.File]::WriteAllText($config, (New-Fixture $Variant))
        $configHash = (Get-FileHash -LiteralPath $config).Hash
        Copy-Item -LiteralPath $Exe -Destination $app
        if ((Get-FileHash -LiteralPath $app).Hash -ne $exeHash) { throw 'Executable changed.' }
        $start = [Diagnostics.ProcessStartInfo]::new($app)
        $start.UseShellExecute = $false
        $start.WorkingDirectory = $dir
        $start.EnvironmentVariables['APPDATA'] = $dir
        $start.EnvironmentVariables['LOCALAPPDATA'] = $dir
        Assert-NoInstance
        $dock = [Diagnostics.Process]::Start($start)
        try {
            if (!$dock.WaitForInputIdle(15000)) { throw 'Test dock not ready.' }
            Start-Sleep -Seconds 5
            if ($dock.HasExited -or ![GoliDeck.IdleDock]::IsOwner($dock.Id)) { throw 'Test dock not ready.' }
            $before = Get-ExtraCounters $dock
            & "$PSScriptRoot\dock-soak.ps1" -ProcessId $dock.Id -SmokeSeconds 30 -IntervalSeconds 1 -OutputPath $csv
            $after = Get-ExtraCounters $dock
        } finally {
            # Only the dock owned by this Process.Start handle may be closed.
            if (!$dock.HasExited) {
                if (![GoliDeck.IdleDock]::Close($dock.Id) -or !$dock.WaitForExit(5000)) {
                    if (!$dock.HasExited) { $dock.Kill(); $dock.WaitForExit() }
                    throw 'Test dock did not close normally; discard this run.'
                }
            }
        }
        $afterHash = (Get-FileHash -LiteralPath $config).Hash
        if ($dock.ExitCode -ne 0 -or $afterHash -ne $configHash) {
            throw "Abnormal exit or changed configuration. exit=$($dock.ExitCode) config_changed=$($afterHash -ne $configHash)"
        }
        $summary = & "$PSScriptRoot\summarize-soak.ps1" -Path $csv -PassThru
        if ($summary.Samples -ne 31) { throw 'Expected 31 samples.' }
        [pscustomobject]@{
            Mode = $Variant
            ExeSha256 = $exeHash
            ConfigSha256 = $configHash
            Csv = $csv
            PrivateWsBytesBefore = $before.PrivateWs
            PrivateWsBytesAfter = $after.PrivateWs
            GpuStatusBefore = $before.GpuStatus
            GpuStatusAfter = $after.GpuStatus
            GpuEngineMs = Get-GpuEngineMs $before.Engines $after.Engines
            Summary = $summary
        }
    } catch {
        $keep = $true
        Write-Warning "Retained fixture for diagnosis: $dir"
        throw
    } finally {
        if ($dock) { $dock.Dispose() }
        if (!$keep) { Remove-Item -LiteralPath $dir -Recurse -Force }
    }
}

$variants = if ($Mode -eq 'All') { 'Default', 'Indicator', 'Management', 'Both' } else { $Mode }
if ($Preview) {
    foreach ($variant in $variants) { "# $variant"; New-Fixture $variant }
    return
}
Assert-NoInstance
if (!$IsolatedSession) { throw 'Use -IsolatedSession only in a dedicated test account or VM.' }
if (![Environment]::UserInteractive) { throw 'A Windows desktop session is required.' }
$exeHash = (Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash
if (!('GoliDeck.IdleDock' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace GoliDeck {
    public static class IdleDock {
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        static extern IntPtr FindWindow(string className, string title);
        [DllImport("user32.dll")]
        static extern uint GetWindowThreadProcessId(IntPtr window, out int pid);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
        static IntPtr OwnedWindow(int pid) {
            int owner;
            var hwnd = FindWindow("GoliDeck.Dock", null);
            return hwnd != IntPtr.Zero && GetWindowThreadProcessId(hwnd, out owner) != 0 && owner == pid
                ? hwnd : IntPtr.Zero;
        }
        public static bool IsOwner(int pid) { return OwnedWindow(pid) != IntPtr.Zero; }
        public static bool Close(int pid) {
            var hwnd = OwnedWindow(pid);
            return hwnd != IntPtr.Zero && PostMessage(hwnd, 0x0010, IntPtr.Zero, IntPtr.Zero); // WM_CLOSE
        }
    }
}
'@
}

# Serialize concurrent harness invocations without taking the application's mutex.
$created = $false
$guard = [Threading.Mutex]::new($false, 'GoliDeck.MeasureRunning', [ref]$created)
try {
    if (!$created) { throw 'Another idle measurement is in progress.' }
    $outputDir = Join-Path ([IO.Path]::GetTempPath()) ("golideck-idle-" + [guid]::NewGuid())
    $null = New-Item -ItemType Directory -Path $outputDir
    Write-Host "Sampler CSV directory: $outputDir"
    foreach ($variant in $variants) { Measure-IdleDock $variant }
} finally {
    $guard.Dispose()
}
