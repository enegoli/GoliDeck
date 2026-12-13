<#
.SYNOPSIS
    GoliDeck regression, lint and release verification. Run from Windows x64.
.PARAMETER Quick
    Run locked workspace tests, required regression checks and strict Clippy only.
.PARAMETER RenderSmoke
    Also run the audited executable's offscreen rendering checks in a portable fixture.
#>
[CmdletBinding(DefaultParameterSetName = 'Full')]
param(
    [Parameter(ParameterSetName = 'Quick')][switch]$Quick,
    [Parameter(ParameterSetName = 'Full')][switch]$RenderSmoke
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

$results = @()

function Invoke-CheckedTests {
    param([string[]]$CargoArgs, [string[]]$Required)
    # A zero exit status alone also covers deleted, filtered and ignored tests.
    $lines = cargo test --locked @CargoArgs --format pretty --color never
    $code = $LASTEXITCODE
    $lines | Out-Host
    if ($code -ne 0) { throw "cargo test exited with code $code" }
    foreach ($test in $Required) {
        if ($lines -cnotcontains "test $test ... ok") {
            throw "Required test did not pass: $test"
        }
    }
    Write-Host "Confirmed $($Required.Count) required test(s)."
}

function Invoke-Step {
    param(
        [string]$Name,
        [scriptblock]$Action
    )
    Write-Host ""
    Write-Host "=== [$Name] ===" -ForegroundColor Cyan
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        & $Action
        if ($LASTEXITCODE -ne 0) {
            throw "Command exited with code $LASTEXITCODE"
        }
        $sw.Stop()
        Write-Host "PASS: $Name ($([Math]::Round($sw.Elapsed.TotalSeconds, 2))s)" -ForegroundColor Green
        $script:results += [PSCustomObject]@{ Step = $Name; Status = "PASS"; Seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 2) }
    } catch {
        $sw.Stop()
        Write-Host "FAIL: $Name - $_" -ForegroundColor Red
        $script:results += [PSCustomObject]@{ Step = $Name; Status = "FAIL"; Seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 2) }
        throw
    }
}

try {
    $iatTest = 'release_binary_iat_matches_allowlist'
    Invoke-Step "Workspace tests + required regressions" {
        # The workspace includes core. Never audit a leftover release exe before building.
        Invoke-CheckedTests -CargoArgs @('--workspace', '--', '--skip', $iatTest) -Required @(
            'core_crate_forbids_unsafe_and_win32_deps'
            'default_tests_forbid_live_os_probing'
            'workspace_forbids_high_av_risk_and_dangerous_apis'
            'core_test_binary_iat_has_no_high_risk_win32_apis'
            'config::tests::pending_defaults_cannot_replace_a_repair_until_explicitly_resolved'
            'config::tests::simultaneous_dock_and_settings_saves_keep_both_edits'
            'config::tests::same_section_conflict_preserves_disk_and_requires_backup_for_replacement'
            'config::tests::dock_does_not_commit_a_preview_and_settings_keep_a_fetched_title'
            'config::tests::late_web_title_cannot_overwrite_a_manual_rename_from_settings'
            'config::tests::import_preserves_existing_bytes_and_aborts_if_unreadable'
            'web::resource_tests::favicon_success_after_timeout_retries_only_the_title_after_a_day'
            'web::resource_tests::legacy_icon_cache_does_not_block_titles_or_share_title_failures'
            'dock::input::tests::drag_over_does_not_probe_links_or_stacks'
            'dock::launch::tests::missing_stack_folder_is_not_a_drop_target'
            'dock::launch::tests::rejected_drops_warn_but_ordinary_clicks_do_not'
            'dock::launch::tests::extracts_apps_folder_aumid_for_activation'
            'config::style::tests::label_mode_preserves_old_settings_and_round_trips'
        )
    }

    Invoke-Step "Clippy (deny warnings)" {
        cargo clippy --locked --workspace --all-targets -- -D warnings
    }

    if ($Quick) {
        Write-Host "Quick checks only: release build, PE audit, render smoke and cargo audit not run."
        $results | Format-Table -AutoSize
        exit 0
    }

    Invoke-Step "Release build (GoliDeck.exe)" {
        $artifacts = @(cargo build --locked --release --bin GoliDeck --message-format=json-render-diagnostics |
            ConvertFrom-Json | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'GoliDeck' -and $_.executable })
        if ($LASTEXITCODE -ne 0 -or $artifacts.Count -ne 1) {
            throw "Expected one executable from a successful release build."
        }
        $script:releaseExe = (Get-Item -LiteralPath $artifacts[0].executable).FullName
    }

    Invoke-Step "PE IAT allowlist audit" {
        Write-Host "Auditing PE IAT of: $releaseExe"
        $prevAudit = $env:GOLIDECK_AUDIT_EXE
        try {
            $env:GOLIDECK_AUDIT_EXE = $releaseExe
            Invoke-CheckedTests -CargoArgs @(
                '-p', 'golideck-core', '--test', 'security_guard', '--', '--exact', $iatTest, '--show-output'
            ) -Required @($iatTest)
        } finally {
            if ($null -eq $prevAudit) {
                Remove-Item Env:GOLIDECK_AUDIT_EXE -ErrorAction SilentlyContinue
            } else {
                $env:GOLIDECK_AUDIT_EXE = $prevAudit
            }
        }
    }

    if ($RenderSmoke) {
        Invoke-Step "Offscreen portable render smoke" {
            & "$PSScriptRoot/render-smoke.ps1" -Exe $releaseExe
        }
    } else {
        $results += [PSCustomObject]@{ Step = "Render smoke (-RenderSmoke)"; Status = "SKIP"; Seconds = 0 }
    }

    $hasAudit = $false
    try {
        $null = & cargo audit --version 2>$null
        if ($LASTEXITCODE -eq 0) { $hasAudit = $true }
    } catch {
        $hasAudit = $false
    }
    if ($hasAudit) {
        Invoke-Step "cargo audit" {
            cargo audit
        }
    } else {
        Write-Host "SKIP: cargo-audit is not installed (install with 'cargo install cargo-audit' to enable)." -ForegroundColor Yellow
        $results += [PSCustomObject]@{ Step = "cargo audit"; Status = "SKIP"; Seconds = 0 }
    }

    Write-Host ""
    Write-Host "=== Security Harness Summary ===" -ForegroundColor Green
    $results | Format-Table -AutoSize
    exit 0
} catch {
    Write-Host ""
    Write-Host "=== Security Harness Summary (FAILED) ===" -ForegroundColor Red
    $results | Format-Table -AutoSize
    exit 1
} finally {
    Pop-Location
}
