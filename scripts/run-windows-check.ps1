[CmdletBinding()]
param([switch]$Clippy)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$art = Join-Path $root '.artifacts\p4-windows'; $log = Join-Path $art 'windows-check.log'
New-Item -ItemType Directory -Path $art -Force | Out-Null
Set-Content -LiteralPath $log -Value "# P4 Windows check $(Get-Date -Format o)" -Encoding UTF8
$cargo = Join-Path $root '.tools\cargo\bin\cargo.exe'
if (Test-Path -LiteralPath $cargo) {
    $env:CARGO_HOME = Join-Path $root '.tools\cargo'; $env:RUSTUP_HOME = Join-Path $root '.tools\rustup'
    $env:PATH = (Split-Path -Parent $cargo) + [IO.Path]::PathSeparator + $env:PATH
} else { $cargo = (Get-Command cargo -ErrorAction Stop).Source }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$worker = Join-Path $target 'release\patchhub-worker.exe'; $ev = Join-Path $art 'windows-real-sf.json'
function Invoke-Step([string]$Name, [string[]]$Cmd) {
    Write-Host "== $Name =="; "== $Name ==" | Tee-Object -FilePath $log -Append | Out-Null
    & $Cmd[0] @($Cmd | Select-Object -Skip 1) 2>&1 | Tee-Object -FilePath $log -Append
    if ($LASTEXITCODE -ne 0) { "FAILED: $Name (exit $LASTEXITCODE). See $log" | Tee-Object -FilePath $log -Append; exit $LASTEXITCODE }
}
Push-Location $root
try {
    Invoke-Step 'build patchhub-worker (release)' @($cargo,'build','--release','-p','patchhub-installer-worker','--bin','patchhub-worker')
    if (-not (Test-Path -LiteralPath $worker)) { "FAILED: release worker missing at $worker. See $log" | Tee-Object -FilePath $log -Append; exit 1 }
    $env:SF_WORKER_TEST_BIN = $worker; $env:P3_EVIDENCE_PATH = $ev
    "SF_WORKER_TEST_BIN=$worker`nP3_EVIDENCE_PATH=$ev" | Tee-Object -FilePath $log -Append | Out-Null
    if ($Clippy) { Invoke-Step 'clippy (core/cli/worker)' @($cargo,'clippy','-p','patchhub-core','-p','patchhub-cli','-p','patchhub-installer-worker','--all-targets','--','-D','warnings') }
    Invoke-Step 'core/cli tests' @($cargo,'test','-p','patchhub-core','-p','patchhub-cli')
    Invoke-Step 'exe_orchestrator production tests (ignored)' @($cargo,'test','-p','patchhub-core','--lib','installer::exe_orchestrator::tests','--','--ignored','--nocapture')
    & (Join-Path $PSScriptRoot 'build-windows-flutter.ps1'); if ($LASTEXITCODE -ne 0) { throw 'Flutter Windows check failed' }
    "OK: P4 Windows check passed. Evidence: $ev; log: $log" | Tee-Object -FilePath $log -Append
} finally { Pop-Location }
