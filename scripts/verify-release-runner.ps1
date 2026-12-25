# Only for a disposable GitHub-hosted Windows runner after the -Deep audit.
# Never run a setup against a developer's installation or settings.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:GOLIDECK_TEST_RUNNER -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_HEAD_REF -notlike 'release/v*') {
    throw 'Release verification requires a clean GitHub-hosted Windows runner.'
}
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
if ($env:GITHUB_HEAD_REF -cne "release/v$version") { throw 'Branch and package versions differ.' }
$previous = Join-Path $env:RUNNER_TEMP 'GoliDeck-Setup-0.1.10.exe'
if ((Get-FileHash -LiteralPath $previous).Hash -ne '2a9761d8e86b43c33a0764097c67fbf9432a49b4d8db8637c78240e0845db54d') {
    throw 'Unexpected previous installer.'
}
$app = Join-Path $env:RUNNER_TEMP 'GoliDeck-Install'
$profileDir = Join-Path $env:APPDATA 'GoliDeck'
if ((Test-Path $app) -or (Test-Path $profileDir) -or (Test-Path 'target/installer') -or
    (Get-Process -Name GoliDeck -ErrorAction SilentlyContinue)) { throw 'Expected a clean runner.' }

$exe = (Get-Item 'target/release/GoliDeck.exe').FullName
$expected = (Get-FileHash -LiteralPath $exe).Hash
& ./installer/build-installer.ps1 -VerifiedExe $exe
& ./installer/build-portable.ps1 -SkipBuild
$setup = Get-Item "target/installer/GoliDeck-Setup-$version.exe"
$zip = Get-Item "target/installer/GoliDeck-$version-portable-x64.zip"
& ./scripts/verify-portable.ps1 -Zip $zip.FullName -Exe $exe

function Invoke-Setup([string]$Path, [switch]$Uninstall) {
    $arguments = '/VERYSILENT /NORESTART /SUPPRESSMSGBOXES'
    if (!$Uninstall) { $arguments += " /DIR=`"$app`" /TASKS=`"!autostart,!desktopicon`"" }
    $process = Start-Process -FilePath $Path -ArgumentList $arguments -Wait -PassThru
    if ($process.ExitCode -ne 0) { throw "Setup failed: $($process.ExitCode)" }
}

$installed = Join-Path $app 'GoliDeck.exe'
function Assert-Installed {
    if ((Get-FileHash -LiteralPath $installed).Hash -ne $expected) { throw 'Installed EXE differs from audited build.' }
    $files = @(Get-ChildItem -LiteralPath $app -Force | Where-Object { $_.Name -notmatch '^unins\d+\.(exe|dat|msg)$' })
    if (Compare-Object @('GoliDeck.exe', 'LICENSE.txt', 'THIRD-PARTY-LICENSES.txt') $files.Name) {
        throw 'Unexpected installed files.'
    }
}
function Remove-TestInstall {
    Invoke-Setup (Join-Path $app 'unins000.exe') -Uninstall
    if (Test-Path $installed) { throw 'Uninstall left the application behind.' }
}
Invoke-Setup $setup.FullName
Assert-Installed
if (Test-Path $profileDir) { throw 'Clean install created unexpected profile data.' }
Remove-TestInstall
Invoke-Setup $previous
if (!(Test-Path $installed) -or (Get-FileHash $installed).Hash -eq $expected) { throw 'Old version not installed.' }
$null = New-Item -ItemType Directory -Path $profileDir -Force
$config = Join-Path $profileDir 'config.toml'
if (Test-Path $config) { throw 'Unexpected pre-existing config.' }
[IO.File]::WriteAllText($config, "items = []`n[glass]`ntint_opacity = 37`n")
$before = (Get-FileHash $config).Hash
Invoke-Setup $setup.FullName
Assert-Installed
if ((Get-FileHash $config).Hash -ne $before) { throw 'Upgrade changed settings.' }
Remove-TestInstall
if ((Get-FileHash $config).Hash -ne $before) { throw 'Uninstall changed settings.' }

$sums = foreach ($file in @($setup, $zip)) {
    "$((Get-FileHash -LiteralPath $file.FullName).Hash)  $($file.Name)"
}
$sums | Set-Content -LiteralPath 'target/installer/SHA256SUMS.txt' -Encoding Ascii
$sums
Write-Host "Verified fresh install, upgrade, removal and settings retention. Installed EXE SHA-256: $expected"
