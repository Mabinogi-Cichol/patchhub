"""Exercise single-field bumps, preservation, CLI boundaries and stale metadata."""
import json, os, shutil, subprocess, sys, tempfile, tomllib, unittest
from pathlib import Path
from unittest.mock import patch
import project_version as versions
from update_manifest import prepare


class ProjectVersionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.addCleanup(self.tmp.cleanup); self.root = Path(self.tmp.name)
        env = patch.dict(os.environ, {'GITHUB_REF': ''}); env.start(); self.addCleanup(env.stop)
        for rel in ('Cargo.toml', 'Cargo.lock', 'package-lock.json', 'apps/decky/package.json', 'packages/ui/package.json',
                    'apps/windows-flutter/pubspec.yaml', 'scripts/project_version.py', 'scripts/windows-update.ps1'):
            t = self.root / rel; t.parent.mkdir(parents=True, exist_ok=True); shutil.copyfile(versions.ROOT / rel, t)
        self.members = tomllib.loads(self.read('Cargo.toml'))['workspace']['members']
        for mem in self.members:
            t = self.root / mem / 'Cargo.toml'; t.parent.mkdir(parents=True); shutil.copyfile(versions.ROOT / mem / 'Cargo.toml', t)

    def read(self, rel): return (self.root / rel).read_text(encoding='utf-8')
    def snapshot(self): return {p.relative_to(self.root).as_posix(): p.read_bytes() for p in self.root.rglob('*') if p.is_file()}
    def bump(self, ver):
        cur = versions.project_version(self.root)
        (self.root / 'Cargo.toml').write_text(self.read('Cargo.toml').replace(f'version = "{cur}"', f'version = "{ver}"', 1), encoding='utf-8')

    def test_sync_check_semver_invalid_tag_and_cli(self):
        before = self.snapshot()
        self.assertEqual(versions.synchronize(self.root), []); self.assertEqual(self.snapshot(), before)
        old_cargo, old_npm = tomllib.loads(self.read('Cargo.lock')), json.loads(self.read('package-lock.json'))
        names = {tomllib.loads(self.read(m + '/Cargo.toml'))['package']['name'] for m in self.members}
        self.bump('9.8.7')
        with patch.dict(os.environ, {'GITHUB_REF': 'refs/tags/v9.8.6'}), self.assertRaisesRegex(ValueError, 'Release Tag differs'):
            versions.synchronize(self.root)
        with self.assertRaises(ValueError) as err: versions.check(self.root)
        for r in ('Cargo.lock', 'package-lock.json', 'pubspec.yaml', 'apps/decky/package.json', 'packages/ui/package.json'):
            self.assertIn(r, str(err.exception))
        (self.root / 'Cargo.lock').write_text('# hdr\n' + self.read('Cargo.lock'), encoding='utf-8')
        changed = versions.synchronize(self.root)
        self.assertEqual(set(changed), {'apps/decky/package.json', 'packages/ui/package.json', 'apps/windows-flutter/pubspec.yaml', 'Cargo.lock', 'package-lock.json'})
        self.assertEqual(versions.check(self.root), '9.8.7')
        self.assertTrue(self.read('Cargo.lock').startswith('# hdr\n'))
        for o, n in zip(old_cargo['package'], tomllib.loads(self.read('Cargo.lock'))['package'], strict=True):
            self.assertEqual(n, {**o, 'version': '9.8.7'} if o['name'] in names and 'source' not in o else o)
        new_npm = json.loads(self.read('package-lock.json'))
        for loc, old in old_npm['packages'].items():
            if loc not in ('apps/decky', 'packages/ui'): self.assertEqual(new_npm['packages'][loc], old)
        for ver, exp in (('9.8.7-rc.1', '9.8.7-rc.1+1'), ('9.8.7+42', '9.8.7+42'), ('9.8.7-rc.1+build.sha', '9.8.7-rc.1+build.sha')):
            self.bump(ver); versions.synchronize(self.root)
            self.assertEqual(versions.check(self.root), ver); self.assertIn(f'version: {exp}', self.read('apps/windows-flutter/pubspec.yaml'))
        orig = self.read('Cargo.toml'); cur = versions.project_version(self.root)
        for bad in ('01.2.3', '1.2', '1.2.3-01', '1.2.3+', 'v1.2.3', '1.2.3-a..b'):
            (self.root / 'Cargo.toml').write_text(orig.replace(f'version = "{cur}"', f'version = "{bad}"', 1), encoding='utf-8')
            snap = self.snapshot()
            with self.assertRaisesRegex(ValueError, 'valid SemVer'): versions.synchronize(self.root)
            self.assertEqual(self.snapshot(), snap)
        (self.root / 'Cargo.toml').write_text(orig, encoding='utf-8')
        ver, ch = versions.set_version('1.2.3', self.root)
        self.assertEqual((ver, 'Cargo.toml' in ch, versions.check(self.root)), ('1.2.3', True, '1.2.3'))
        self.assertEqual(versions.bump_version('patch', self.root)[0], '1.2.4')
        self.assertEqual(versions.bump_version('minor', self.root)[0], '1.3.0')
        self.assertEqual(versions.bump_version('major', self.root)[0], '2.0.0')
        with self.assertRaises(ValueError): versions.set_version('not-a-semver', self.root)
        script = self.root / 'scripts/project_version.py'; self.bump('9.9.9')
        self.assertEqual(subprocess.run([sys.executable, str(script), '--check'], capture_output=True, text=True).returncode, 1)
        self.assertEqual(subprocess.run([sys.executable, str(script), '--sync'], capture_output=True, text=True).returncode, 0)
        self.assertEqual(subprocess.run([sys.executable, str(script)], capture_output=True, text=True).stdout.strip(), '9.9.9')
        bundle = self.root / 'bundle'; bundle.mkdir(); prepare(bundle, '0.0.1', root=self.root)
        files = prepare(bundle, root=self.root)
        self.assertEqual(json.loads((bundle / 'app-version.json').read_text())['version'], '9.9.9')
        self.assertEqual(set(files), {p.name for p in bundle.iterdir()})
        (self.root / 'Cargo.lock').write_text('version = 4\n', encoding='utf-8'); self.bump('9.9.8')
        with self.assertRaisesRegex(ValueError, 'missing workspace packages'): versions.synchronize(self.root)

    @unittest.skipUnless(os.name == 'nt', 'Windows preview requires pwsh')
    def test_windows_preview_and_decky_staging_sync(self):
        for rel in ('scripts/build-windows-flutter.ps1', 'scripts/update_manifest.py', 'apps/windows-flutter/.flutter-version',
                    'scripts/licenses/sfextract-MIT.txt', 'scripts/licenses/Lua-5.4-LICENSE.txt', 'scripts/licenses/mlua-MIT.txt',
                    'scripts/sync-project-version.mjs', 'apps/decky/scripts/package-plugin.mjs'):
            t = self.root / rel; t.parent.mkdir(parents=True, exist_ok=True); shutil.copyfile(versions.ROOT / rel, t)
        for rel in ('LICENSE', 'packages/contracts/generated/v5.schema.json', 'packages/contracts/generated/protocol.py',
                    'apps/remote-web/dist/licenses.md', 'apps/remote-web/dist/index.html', 'apps/remote-web/dist/app.js', 'apps/remote-web/dist/style.css',
                    'target/release/patchhub-core.exe', 'target/release/patchhub-worker.exe', 'scripts/install-decky.py'):
            t = self.root / rel; t.parent.mkdir(parents=True, exist_ok=True); t.write_text('fixture', encoding='utf-8')
        (self.root / 'apps/windows-flutter/assets').mkdir()
        sdk = self.root / 'fake sdk'; (sdk / 'bin/cache/dart-sdk').mkdir(parents=True)
        for rel in ('LICENSE', 'bin/cache/dart-sdk/LICENSE'): (sdk / rel).write_text('lic', encoding='utf-8')
        (sdk / 'bin/flutter.bat').write_text('@echo off\nif "%1"=="--version" (if "%2"=="--machine" (echo {"frameworkVersion":"3.47.7"}) else (echo Flutter 3.47.7))\nexit /b 0\n', encoding='utf-8')
        (sdk / 'bin/npm.cmd').write_text('@echo off\nexit /b 0\n', encoding='utf-8')
        bundle = self.root / 'apps/windows-flutter/build/windows/x64/runner/Release'
        remote_b = bundle / 'data/flutter_assets/packages/patchhub_remote_web'; (remote_b / 'dist').mkdir(parents=True)
        (remote_b / 'dist/app.js').write_text('vue', encoding='utf-8'); (remote_b / 'index.html').write_text('old', encoding='utf-8')
        (bundle / 'resources').mkdir(); (bundle / 'resources/catalog.json').write_text('old', encoding='utf-8')
        prepare(bundle, '0.0.1', root=self.root); self.bump('9.8.7')
        r = subprocess.run(['pwsh', '-NoProfile', '-File', str(self.root / 'scripts/build-windows-flutter.ps1'),
                            '-Flutter', str(sdk / 'bin/flutter.bat'), '-SkipRust', '-Preview'], capture_output=True, text=True, encoding='utf-8',
                           env={**os.environ, 'PATH': str(sdk / 'bin') + os.pathsep + os.environ['PATH']})
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertEqual(([p.name for p in remote_b.iterdir()], json.loads((bundle / 'app-version.json').read_text())['version']), (['dist'], '9.8.7'))
        app = self.root / 'apps/decky'
        for rel in ('main.py', 'plugin.json', 'README.md', 'dist/index.js', 'backend/bridge.py', 'backend/source_service.py', 'backend/source_browser.py',
                    'backend/tasks.py', 'backend/plugin_settings.py', 'backend/state_host.py', 'backend/protocol_validation.py', 'backend/app_update.py', 'backend/remote_server.py'):
            t = app / rel; t.parent.mkdir(parents=True, exist_ok=True); t.write_text('fixture', encoding='utf-8')
        for n in ('patchhub-core', 'patchhub-worker'):
            t = self.root / 'target/linux/release' / n; t.parent.mkdir(parents=True, exist_ok=True); t.write_bytes(b'\x7fELFfixture')
        (app / 'plugin-output').mkdir(); (app / 'plugin-output/package.json').write_text('{"version":"0.0.1"}', encoding='utf-8')
        self.bump('9.8.8')
        r2 = subprocess.run(['node', str(app / 'scripts/package-plugin.mjs')], capture_output=True, text=True)
        self.assertEqual(r2.returncode, 0, r2.stdout + r2.stderr)
        self.assertEqual(json.loads((app / 'plugin-output/package.json').read_text())['version'], '9.8.8')
        self.assertEqual({p.name for p in (app / 'plugin-output/bin').iterdir()}, {'patchhub-core', 'patchhub-worker', 'runtime.json'})
