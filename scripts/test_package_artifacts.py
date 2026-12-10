"""Packaging boundaries: fixed Rust runtimes, provenance and no second engine."""
import hashlib, importlib.util, json, os, sys, tempfile, unittest, zipfile
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('packager', Path(__file__).with_name('package-artifacts.py'))
packager = importlib.util.module_from_spec(spec); spec.loader.exec_module(packager)


class PackagingTests(unittest.TestCase):
    def setUp(self):
        env = patch.dict(os.environ, {'GITHUB_REF': ''}); env.start(); self.addCleanup(env.stop)

    def write(self, root, path, data=b'fixture'):
        t = root / path; t.parent.mkdir(parents=True, exist_ok=True); t.write_bytes(data)

    def run_package(self, root, platform):
        with patch.object(packager, 'ROOT', root), patch.object(packager, 'OUTPUT', root / '.artifacts'), patch.object(sys, 'argv', ['package-artifacts.py', '--platform', platform]):
            packager.main()

    def fixture(self, root, windows=False):
        self.write(root, 'Cargo.toml', b'[workspace.package]\nversion = "1.2.3"\n')
        self.write(root, 'scripts/windows-update.ps1', Path(__file__).with_name('windows-update.ps1').read_bytes())
        self.write(root, 'Cargo.lock', b'cargo lock'); self.write(root, 'package-lock.json', b'npm lock')
        plugin = root / 'apps/decky/plugin-output'; self.write(plugin, 'package.json', b'{"version":"1.2.3"}')
        for n in packager.SCRIPT_LICENSES:
            self.write(root, 'scripts/licenses/' + n, n.encode()); self.write(plugin, 'licenses/' + n, n.encode())
        for n in packager.PRODUCTION_BACKEND: self.write(plugin, 'backend/' + n)
        proto = (packager.ROOT / 'packages/contracts/generated/protocol.py').read_bytes()
        self.write(root, 'packages/contracts/generated/protocol.py', proto); self.write(plugin, 'backend/protocol.py', proto)
        files = []
        for n in ('patchhub-core', 'patchhub-worker'):
            d = b'\x7fELF' + n.encode(); self.write(plugin, 'bin/' + n, d)
            files.append({'path': 'bin/' + n, 'size': len(d), 'sha256': hashlib.sha256(d).hexdigest()})
        self.write(plugin, 'bin/runtime.json', json.dumps({'protocol_version': 5, 'worker_protocol': 1, 'files': files}).encode())
        props = [{'name': 'patchhub:reference-commit', 'value': packager.SFEXTRACT_COMMIT}]
        for src, dst, pre in packager.INSTALLER_FILES:
            d = src.encode(); self.write(root, src, d)
            if dst: self.write(plugin, dst, d); props.append({'name': f'patchhub:{pre}-path', 'value': dst})
            props.extend([{'name': f'patchhub:{pre}-source', 'value': src}, {'name': f'patchhub:{pre}-sha256', 'value': hashlib.sha256(d).hexdigest()}])
        inv = {'metadata': {'component': {'version': '1.2.3'}, 'properties': [{'name': f'patchhub:{n}-lock-sha256', 'value': hashlib.sha256((root / p).read_bytes()).hexdigest()} for n, p in [('cargo', 'Cargo.lock'), ('npm', 'package-lock.json')]]},
               'components': [{'name': 'patchhub-rust-installer', 'version': '1', 'licenses': [{'expression': 'MIT'}], 'properties': props}]}
        if windows:
            bundle = root / 'apps/windows-flutter/build/windows/x64/runner/Release'
            for p in ('patchhub.exe', 'patchhub-core.exe', 'patchhub-worker.exe', 'flutter_windows.dll', 'msvcp140.dll', 'vcruntime140.dll',
                      'vcruntime140_1.dll', 'url_launcher_windows_plugin.dll', 'window_manager_plugin.dll', 'screen_retriever_windows_plugin.dll',
                      'webview_flutter_windows_plugin.dll', 'WebView2Loader.dll', 'data/icudtl.dat', 'data/app.so', 'data/flutter_assets/AssetManifest.bin',
                      'data/flutter_assets/NOTICES.Z', 'resources/licenses/Flutter-LICENSE', 'resources/licenses/Dart-LICENSE'):
                self.write(bundle, p)
            self.write(root, 'apps/windows-flutter/pubspec.lock', b'dart lock')
            self.write(root, 'docs/client-guide.md'); self.write(root, 'docs/privacy.md')
            inv['metadata']['properties'].append({'name': 'patchhub:dart-lock-sha256', 'value': hashlib.sha256(b'dart lock').hexdigest()})
        self.write(root, '.artifacts/dependencies.cdx.json', json.dumps(inv).encode())
        return plugin

    def test_decky_and_windows_valid_packages(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); self.fixture(root); self.run_package(root, 'decky')
            with zipfile.ZipFile(root / '.artifacts/patchhub-decky.zip') as z:
                for n in ('patchhub-core', 'patchhub-worker'): self.assertEqual(z.getinfo('patchhub/bin/' + n).external_attr >> 16 & 0o777, 0o755)
                self.assertFalse(any('schema.json' in n for n in z.namelist()))
                self.assertEqual(z.read('patchhub/backend/protocol.py'), (root / 'packages/contracts/generated/protocol.py').read_bytes())
                self.assertIn('patchhub/dependencies.cdx.json', z.namelist())
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); self.fixture(root, windows=True)
            self.write(root, 'apps/decky/plugin-output/bin/patchhub-worker', b'bad')
            self.write(root, 'apps/windows-flutter/build/windows/x64/runner/Release/.patchhub-maintenance.lock', b'')
            self.run_package(root, 'windows')
            with zipfile.ZipFile(root / '.artifacts/patchhub-windows-portable.zip') as z:
                self.assertNotIn('.patchhub-maintenance.lock', z.namelist())
                self.assertEqual(set(json.loads(z.read('update-manifest.json'))['files']), set(z.namelist()))
                self.assertIn('dependencies.cdx.json', z.namelist())

    def test_packaging_rejections(self):
        cases = [
            ('decky', lambda r, p: self.write(p, 'debug-update-source.json', b'{"base_url":"http://127.0.0.1:1/x"}'), ValueError, 'debug update source'),
            ('decky', lambda r, p: self.write(p, 'licenses/Lua-5.4-LICENSE.txt', b'stale'), ValueError, 'Lua-5.4-LICENSE'),
            ('decky', lambda r, p: self.write(p, 'package.json', b'{"version":"1.2.2"}'), ValueError, 'Rebuild Decky plugin'),
            ('decky', lambda r, p: self.write(p, 'backend/publisher.py'), ValueError, 'unexpected or missing'),
            ('decky', lambda r, p: self.write(p, 'backend/protocol.py', b'old'), ValueError, 'generated contract mismatch'),
            ('decky', lambda r, p: (p / 'bin/patchhub-worker').unlink(), (ValueError, FileNotFoundError), ''),
            ('decky', lambda r, p: (p / 'bin/patchhub-worker').write_bytes(b'MZ'), ValueError, ''),
            ('windows', lambda r, p: (r / 'apps/windows-flutter/build/windows/x64/runner/Release/data/app.so').unlink(), FileNotFoundError, 'Missing Flutter runtime'),
            ('windows', lambda r, p: (r / '.artifacts/dependencies.cdx.json').unlink(), FileNotFoundError, 'SBOM'),
            ('decky', lambda r, p: self.write(r, '.artifacts/dependencies.cdx.json', (r / '.artifacts/dependencies.cdx.json').read_bytes().replace(b'1.2.3', b'1.2.2')), ValueError, 'Regenerate SBOM'),
        ]
        for plat, mutate, exc, rx in cases:
            with self.subTest(plat=plat, rx=rx), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp); plugin = self.fixture(root, windows=(plat == 'windows')); mutate(root, plugin)
                with self.assertRaisesRegex(exc, rx): self.run_package(root, plat)
                self.assertFalse(list((root / '.artifacts').glob('*.zip')))
        for src, dst, _ in packager.INSTALLER_FILES:
            with tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp); self.fixture(root); self.write(root, src, b'chg')
                with self.assertRaisesRegex(ValueError, 'Regenerate SBOM'): self.run_package(root, 'decky')
            if dst:
                with tempfile.TemporaryDirectory() as tmp:
                    root = Path(tmp); plugin = self.fixture(root); self.write(plugin, dst, b'chg')
                    with self.assertRaisesRegex(ValueError, 'Rebuild Decky plugin'): self.run_package(root, 'decky')
