"""Package already-built clients without game assets or private signing keys."""
import argparse, hashlib, json, shutil, zipfile
from pathlib import Path
from update_manifest import prepare as prepare_update
from project_version import project_version

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / '.artifacts'
INSTALLER_FILES = (
    ('crates/installer-format/Cargo.toml', None, 'format-manifest'),
    ('crates/installer-worker/Cargo.toml', None, 'worker-manifest'),
    ('LICENSE', 'LICENSE', 'project-license'),
    ('scripts/licenses/sfextract-MIT.txt', 'licenses/sfextract-MIT.txt', 'reference-license'),
)
SCRIPT_LICENSES = ('Lua-5.4-LICENSE.txt', 'mlua-MIT.txt')
SFEXTRACT_COMMIT = '21f5c5595a70e9284fff83476c0e307d5b92f573'
PRODUCTION_BACKEND = {'bridge.py', 'source_service.py', 'source_browser.py', 'tasks.py', 'plugin_settings.py', 'state_host.py', 'protocol.py', 'protocol_validation.py', 'app_update.py', 'install-decky.py', 'remote_server.py'}
WIN_REQUIRED = ('patchhub.exe', 'patchhub-core.exe', 'patchhub-worker.exe', 'flutter_windows.dll', 'msvcp140.dll', 'vcruntime140.dll',
                'vcruntime140_1.dll', 'url_launcher_windows_plugin.dll', 'window_manager_plugin.dll', 'screen_retriever_windows_plugin.dll',
                'webview_flutter_windows_plugin.dll', 'WebView2Loader.dll', 'data/icudtl.dat', 'data/app.so',
                'data/flutter_assets/AssetManifest.bin', 'data/flutter_assets/NOTICES.Z', 'resources/licenses/Flutter-LICENSE', 'resources/licenses/Dart-LICENSE')
_sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()


def validate_sbom(sbom, plugin, decky):
    data = json.loads(sbom.read_text(encoding='utf-8'))
    try:
        app_ver = data['metadata']['component']['version']
        props = {i['name']: i['value'] for i in data['metadata']['properties']}
        matches = [i for i in data['components'] if i.get('name') == 'patchhub-rust-installer']
    except (KeyError, TypeError) as err:
        raise ValueError('Regenerate SBOM for current dependencies before packaging') from err
    if app_ver != project_version(ROOT):
        raise ValueError('Regenerate SBOM: application version differs from Cargo.toml')
    for n, p in (('cargo', 'Cargo.lock'), ('npm', 'package-lock.json')):
        if props.get(f'patchhub:{n}-lock-sha256') != _sha(ROOT / p):
            raise ValueError('Regenerate SBOM for current lockfiles before packaging')
    if len(matches) != 1:
        raise ValueError('Regenerate SBOM with the Rust installer before packaging')
    inst = matches[0]; det = {i['name']: i['value'] for i in inst.get('properties', [])}
    if inst.get('version') != '1' or inst.get('licenses') != [{'expression': 'MIT'}] or det.get('patchhub:reference-commit') != SFEXTRACT_COMMIT:
        raise ValueError('Regenerate SBOM for the current Rust installer before packaging')
    for src, pkgd, pre in INSTALLER_FILES:
        d = _sha(ROOT / src)
        if det.get(f'patchhub:{pre}-source') != src or det.get(f'patchhub:{pre}-sha256') != d or (pkgd and det.get(f'patchhub:{pre}-path') != pkgd):
            raise ValueError(f'Regenerate SBOM for current {src} before packaging')
        if decky and pkgd and (not (plugin / pkgd).is_file() or _sha(plugin / pkgd) != d):
            raise ValueError(f'Rebuild Decky plugin for current {src} before packaging')
    return props


def validate_decky(plugin):
    if (plugin / 'debug-update-source.json').exists():
        raise ValueError('Production Decky packages must not contain a debug update source')
    if json.loads((plugin / 'package.json').read_text(encoding='utf-8'))['version'] != project_version(ROOT):
        raise ValueError('Rebuild Decky plugin: application version differs from Cargo.toml')
    for n in SCRIPT_LICENSES:
        if (plugin / 'licenses' / n).read_bytes() != (ROOT / 'scripts/licenses' / n).read_bytes():
            raise ValueError(f'Rebuild Decky plugin for current {n}')
    if {p.name for p in (plugin / 'backend').iterdir()} != PRODUCTION_BACKEND:
        raise ValueError('Rebuild Decky plugin: unexpected or missing production backend modules')
    if (ROOT / 'packages/contracts/generated/protocol.py').read_bytes() != (plugin / 'backend/protocol.py').read_bytes():
        raise ValueError('Rebuild Decky plugin: generated contract mismatch')
    rt = json.loads((plugin / 'bin/runtime.json').read_text(encoding='utf-8'))
    if rt.get('protocol_version') != 5 or rt.get('worker_protocol') != 1:
        raise ValueError('Rebuild Decky plugin: invalid runtime manifest')
    files = rt.get('files', [])
    if {i.get('path') for i in files} != {'bin/patchhub-core', 'bin/patchhub-worker'} or len(files) != 2:
        raise ValueError('Rebuild Decky plugin: incomplete runtime manifest')
    for i in files:
        data = (plugin / i['path']).read_bytes()
        if not data.startswith(b'\x7fELF') or len(data) != i.get('size') or hashlib.sha256(data).hexdigest() != i.get('sha256'):
            raise ValueError('Rebuild Decky plugin: runtime hash mismatch')


def archive(name, entries):
    target = OUTPUT / name
    with zipfile.ZipFile(target, 'w', compression=zipfile.ZIP_DEFLATED) as z:
        for src, dst, exe in entries:
            info = zipfile.ZipInfo(dst); info.create_system, info.compress_type = 3, zipfile.ZIP_DEFLATED
            info.external_attr = (0o100755 if exe else 0o100644) << 16
            z.writestr(info, src.read_bytes())
    return {'file': target.name, 'size': target.stat().st_size, 'sha256': _sha(target)}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--platform', choices=['all', 'windows', 'decky'], default='all')
    platform = p.parse_args().platform
    OUTPUT.mkdir(exist_ok=True)
    sbom, bundle, plugin = OUTPUT / 'dependencies.cdx.json', ROOT / 'apps/windows-flutter/build/windows/x64/runner/Release', ROOT / 'apps/decky/plugin-output'
    if not sbom.is_file(): raise FileNotFoundError('Generate the current SBOM before packaging')
    win_files = None
    if platform in ('all', 'windows'):
        for s, n in ((ROOT / 'docs/client-guide.md', 'client-guide.md'), (ROOT / 'docs/privacy.md', 'privacy.md'), (ROOT / 'LICENSE', 'LICENSE'), (sbom, 'dependencies.cdx.json')):
            shutil.copyfile(s, bundle / n)
        (bundle / 'licenses').mkdir(exist_ok=True)
        for n in ('sfextract-MIT.txt', *SCRIPT_LICENSES): shutil.copyfile(ROOT / 'scripts/licenses' / n, bundle / 'licenses' / n)
        win_files = set(prepare_update(bundle, root=ROOT))
    windows = [(f, f.relative_to(bundle).as_posix(), f.suffix == '.exe') for f in sorted(bundle.rglob('*')) if f.is_file()
               and (win_files is None or f.relative_to(bundle).as_posix() in win_files)
               and f.relative_to(bundle).as_posix() not in ('client-guide.md', 'privacy.md', 'LICENSE', 'licenses/sfextract-MIT.txt', 'dependencies.cdx.json')]
    windows += [(ROOT / 'docs' / n, n, False) for n in ('client-guide.md', 'privacy.md')] + [(ROOT / s, pk, False) for s, pk, _ in INSTALLER_FILES if pk] + [(sbom, sbom.name, False)]
    if platform in ('all', 'decky'):
        if not plugin.is_dir(): raise FileNotFoundError('Build apps/decky package:plugin first')
        validate_decky(plugin)
    decky = [(f, 'patchhub/' + f.relative_to(plugin).as_posix(), f.relative_to(plugin).as_posix() in ('bin/patchhub-core', 'bin/patchhub-worker'))
             for f in sorted(plugin.rglob('*')) if f.is_file()] + [(sbom, 'patchhub/' + sbom.name, False)]
    props = validate_sbom(sbom, plugin, platform in ('all', 'decky'))
    selected = []
    if platform in ('all', 'windows'):
        for n in WIN_REQUIRED:
            if not (bundle / n).is_file(): raise FileNotFoundError(f'Missing Flutter runtime input: {n}')
        if props.get('patchhub:dart-lock-sha256') != _sha(ROOT / 'apps/windows-flutter/pubspec.lock'):
            raise ValueError('Regenerate SBOM with current Flutter dependencies before packaging')
        selected.append(('patchhub-windows-portable.zip', windows))
    if platform in ('all', 'decky'): selected.append(('patchhub-decky.zip', decky))
    for _, entries in selected:
        for src, _, _ in entries:
            if not src.is_file(): raise FileNotFoundError(f'Missing build input: {src}')
    result = [archive(n, e) for n, e in selected]
    (OUTPUT / ('checksums.json' if platform == 'all' else f'checksums-{platform}.json')).write_text(json.dumps(result, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(result, indent=2))


if __name__ == '__main__': main()
