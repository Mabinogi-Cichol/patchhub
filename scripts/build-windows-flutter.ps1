[CmdletBinding()]
param([string]$Flutter = '', [switch]$SkipRust, [switch]$ProtocolTestsOnly, [switch]$Preview)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; $app = Join-Path $root 'apps/windows-flutter'
if (-not $Flutter) {
    $local = Join-Path $root '.tools/flutter/bin/flutter.bat'
    $Flutter = if (Test-Path -LiteralPath $local) { $local } else { (Get-Command flutter -ErrorAction Stop).Source }
}
function Run([string]$Exe, [string[]]$Args_) { & $Exe @Args_; if ($LASTEXITCODE -ne 0) { throw "$Exe failed with exit code $LASTEXITCODE" } }
$py = Get-Command python,py -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $py) { throw 'Python 3.11 or newer is required (python or py)' }
[string[]]$pyArgs = if ($py.Name -eq 'py.exe') { @('-3') } else { @() }
Run $py.Source ($pyArgs + @((Join-Path $PSScriptRoot 'project_version.py'), '--sync'))
Run (Get-Command npm.cmd -ErrorAction Stop).Source @('--prefix', $root, 'run', 'build:remote')
$expected = (Get-Content (Join-Path $app '.flutter-version') -Raw).Trim()
Run $Flutter @('--version')
$verJson = & $Flutter --version --machine; if ($LASTEXITCODE -ne 0) { throw 'Unable to read Flutter version metadata' }
$ver = ($verJson | ConvertFrom-Json).frameworkVersion
if ($ver -ne $expected) { throw "Flutter $expected required; found $ver" }
if (-not $SkipRust) {
    $cargo = Join-Path $root '.tools/cargo/bin/cargo.exe'
    if (Test-Path -LiteralPath $cargo) { $env:CARGO_HOME = Join-Path $root '.tools/cargo'; $env:RUSTUP_HOME = Join-Path $root '.tools/rustup' }
    else { $cargo = (Get-Command cargo -ErrorAction Stop).Source }
    Push-Location $root; try { Run $cargo @('build','--release','--locked','-p','patchhub-cli','-p','patchhub-installer-worker','--bin','patchhub-core','--bin','patchhub-worker') } finally { Pop-Location }
}
Push-Location $app
try {
    Run $Flutter @('pub','get','--enforce-lockfile')
    if (-not $Preview) {
        Run $Flutter @('analyze','--no-pub')
        Run $Flutter $(if ($ProtocolTestsOnly) { @('test','--no-pub','test/wire_contract_test.dart') } else { @('test','--no-pub') })
    }
    $fcache = Join-Path $app '.dart_tool/flutter_build'
    if (Test-Path -LiteralPath $fcache) { Get-ChildItem -LiteralPath $fcache -Filter 'release_bundle_windows-x64_assets.stamp' -File -Recurse | Remove-Item -Force }
    Run $Flutter @('build','windows','--release','--no-pub')
    if (-not $Preview) { $deps = & $Flutter pub deps --json; if ($LASTEXITCODE -ne 0) { throw 'Unable to collect Flutter dependencies' } }
} finally { Pop-Location }
$out = Join-Path $app 'build/windows/x64/runner/Release'
$remAssets = Join-Path $out 'data/flutter_assets/packages/patchhub_remote_web'
foreach ($n in @('index.html','app.js','style.css','tabler.min.css','LICENSE-tabler.txt')) { $p = Join-Path $remAssets $n; if (Test-Path -LiteralPath $p -PathType Leaf) { Remove-Item -LiteralPath $p -Force } }
foreach ($b in @('patchhub-core.exe','patchhub-worker.exe')) { Copy-Item -LiteralPath (Join-Path $root "target/release/$b") -Destination $out }
$res = Join-Path $out 'resources'; New-Item -ItemType Directory -Path (Join-Path $res 'licenses'),(Join-Path $out 'licenses') -Force | Out-Null
foreach ($old in @('catalog.json','signed-catalog.json','trust-keys.json')) { $p = Join-Path $res $old; if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Force } }
$picker = Join-Path $out 'file_selector_windows_plugin.dll'; if (Test-Path -LiteralPath $picker) { Remove-Item -LiteralPath $picker -Force }
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $res
Copy-Item -LiteralPath (Join-Path $root 'scripts/licenses/sfextract-MIT.txt') -Destination (Join-Path $res 'licenses')
Copy-Item -LiteralPath (Join-Path $root 'apps/remote-web/dist/licenses.md') -Destination (Join-Path $res 'licenses/Remote-Web-LICENSES.md')
foreach ($l in @('Lua-5.4-LICENSE.txt','mlua-MIT.txt')) { Copy-Item -LiteralPath (Join-Path $root "scripts/licenses/$l") -Destination (Join-Path $out 'licenses') }
Write-Output "Flutter Windows candidate: $out"
$froot = Split-Path -Parent (Split-Path -Parent (Resolve-Path $Flutter).Path)
Copy-Item -LiteralPath (Join-Path $froot 'LICENSE') -Destination (Join-Path $res 'licenses/Flutter-LICENSE')
Copy-Item -LiteralPath (Join-Path $froot 'bin/cache/dart-sdk/LICENSE') -Destination (Join-Path $res 'licenses/Dart-LICENSE')
& $py.Source @pyArgs (Join-Path $PSScriptRoot 'update_manifest.py') $out; if ($LASTEXITCODE -ne 0) { throw 'Update manifest generation failed' }
if ($Preview) { return }
$ev = Join-Path $root '.artifacts/windows-flutter'; New-Item -ItemType Directory -Path $ev -Force | Out-Null
$verJson | Set-Content -Encoding utf8 (Join-Path $ev 'flutter-version.json')
$deps | Set-Content -Encoding utf8 (Join-Path $ev 'pub-deps.json')
