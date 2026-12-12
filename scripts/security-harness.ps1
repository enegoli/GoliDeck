<#
.SYNOPSIS
    GoliDeck one-command security, AV-hygiene, lint, and PE IAT verification harness.

.DESCRIPTION
    Runs in strict fail-fast order:
      1. Tier 1 + Tier 3 pure tests and static guard (`cargo test -p golideck-core`)
      2. Full workspace default tests (`cargo test --workspace`) - zero live OS probing
      3. Strict Clippy lint check (`cargo clippy --workspace --all-targets -- -D warnings`)
      4. Release build (`cargo build --release`)
      5. Pure-Rust PE Import Address Table (IAT) audit of `GoliDeck.exe` against `security/allowed-imports.txt`
      6. Optional `cargo audit` (if installed)
#>

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

$results = @()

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
    Invoke-Step "1. golideck-core pure & security tests + static guard" {
        cargo test -p golideck-core
    }

    Invoke-Step "2. workspace default tests (Tier 1 + Tier 3, zero live OS probing)" {
        cargo test --workspace
    }

    Invoke-Step "3. clippy (--workspace --all-targets -- -D warnings)" {
        cargo clippy --workspace --all-targets -- -D warnings
    }

    Invoke-Step "4. release build (GoliDeck.exe)" {
        cargo build --release
    }

    Invoke-Step "5. PE IAT allowlist audit (GoliDeck.exe vs security/allowed-imports.txt)" {
        $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot "target" }
        $releaseExe = Join-Path $targetDir "release\GoliDeck.exe"
        if (-not (Test-Path $releaseExe)) {
            throw "Release binary not found at $releaseExe"
        }
        Write-Host "Auditing PE IAT of: $releaseExe"
        $prevAudit = $env:GOLIDECK_AUDIT_EXE
        try {
            $env:GOLIDECK_AUDIT_EXE = $releaseExe
            cargo test -p golideck-core --test security_guard release_binary_iat_matches_allowlist -- --nocapture
        } finally {
            if ($null -eq $prevAudit) {
                Remove-Item Env:GOLIDECK_AUDIT_EXE -ErrorAction SilentlyContinue
            } else {
                $env:GOLIDECK_AUDIT_EXE = $prevAudit
            }
        }
    }

    Write-Host ""
    Write-Host "=== [6. cargo audit (optional)] ===" -ForegroundColor Cyan
    $hasAudit = $false
    try {
        $null = & cargo audit --version 2>$null
        if ($LASTEXITCODE -eq 0) { $hasAudit = $true }
    } catch {
        $hasAudit = $false
    }
    if ($hasAudit) {
        Invoke-Step "6. cargo audit" {
            cargo audit
        }
    } else {
        Write-Host "SKIP: cargo-audit is not installed (install with 'cargo install cargo-audit' to enable)." -ForegroundColor Yellow
        $results += [PSCustomObject]@{ Step = "6. cargo audit"; Status = "SKIP"; Seconds = 0 }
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
