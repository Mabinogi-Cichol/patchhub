[CmdletBinding()]
param([string]$Makensis = '', [string]$Version = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; $bundle = Join-Path $root 'apps/windows-flutter/build/windows/x64/runner/Release'
$py = Get-Command python,py -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $py) { throw 'Python 3.11 or newer is required (python or py)' }
[string[]]$pyArgs = if ($py.Name -eq 'py.exe') { @('-3') } else { @() }
$ver = & $py.Source @pyArgs (Join-Path $PSScriptRoot 'project_version.py')
if ($LASTEXITCODE -ne 0) { throw 'Unable to read application version' }
if ($Version -and $Version -ne $ver) { throw 'NSIS version differs from Cargo.toml' }
$Version = $ver
if (-not $Makensis) {
    $cached = Join-Path $env:LOCALAPPDATA 'tauri/NSIS/makensis.exe'
    $Makensis = if (Test-Path -LiteralPath $cached) { $cached } else { (Get-Command makensis -ErrorAction Stop).Source }
}
$art = Join-Path $root '.artifacts'; New-Item -ItemType Directory -Path $art,(Join-Path $bundle 'licenses') -Force | Out-Null
foreach ($p in @((Join-Path $art 'dependencies.cdx.json'),(Join-Path $root 'docs/client-guide.md'),(Join-Path $root 'docs/privacy.md'),(Join-Path $root 'LICENSE'))) { Copy-Item -LiteralPath $p -Destination $bundle }
foreach ($l in @('sfextract-MIT.txt','Lua-5.4-LICENSE.txt','mlua-MIT.txt')) { Copy-Item -LiteralPath (Join-Path $root "scripts/licenses/$l") -Destination (Join-Path $bundle 'licenses') }
& $py.Source @pyArgs (Join-Path $PSScriptRoot 'update_manifest.py') $bundle; if ($LASTEXITCODE -ne 0) { throw 'Update manifest generation failed' }
if ((Get-Content -LiteralPath (Join-Path $bundle 'app-version.json') -Raw | ConvertFrom-Json).version -ne $Version) { throw 'NSIS version differs from application' }
$inst = Join-Path $art 'patchhub-windows-x64-setup.exe'
& $Makensis /V2 /INPUTCHARSET UTF8 "/DBUNDLE=$bundle" "/DVERSION=$Version" "/DOUTPUT=$inst" (Join-Path $PSScriptRoot 'windows-installer.nsi')
if ($LASTEXITCODE -ne 0) { throw "NSIS failed: $LASTEXITCODE" }
Get-FileHash -LiteralPath $inst -Algorithm SHA256
