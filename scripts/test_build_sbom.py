"""Check the inventory against disposable lockfiles and bundled worker files."""
import base64, hashlib, json, os, shutil, subprocess, sys, tempfile, unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('build-sbom.py')


class BuildSbomTests(unittest.TestCase):
    def test_locked_dependencies_and_bundled_worker_are_disclosed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); scripts, lic_dir = root / 'scripts', root / 'scripts/licenses'; lic_dir.mkdir(parents=True)
            for n in ('build-sbom.py', 'project_version.py'): shutil.copyfile(SCRIPT.with_name(n), scripts / n)
            (root / 'Cargo.toml').write_text('[workspace.package]\nversion = "9.8.7-rc.1"\n', encoding='utf-8')
            for n in ('installer-format', 'installer-worker'):
                m = root / 'crates' / n / 'Cargo.toml'; m.parent.mkdir(parents=True); m.write_bytes(n.encode())
            lic_txt, proj_lic = b'MIT reference license\n', b'MIT License\nCopyright (c) test contributors\n'
            (lic_dir / 'sfextract-MIT.txt').write_bytes(lic_txt); (root / 'LICENSE').write_bytes(proj_lic)
            for n in ('Lua-5.4-LICENSE.txt', 'mlua-MIT.txt'): (lic_dir / n).write_text(n, encoding='utf-8')
            (root / 'Cargo.lock').write_text(f'version = 3\n[[package]]\nname = "locked-rust"\nversion = "1.2.3"\nsource = "registry+https://example.test"\nchecksum = "{"ab" * 32}"\n', encoding='utf-8')
            npm_d = bytes(range(64))
            (root / 'package-lock.json').write_text(json.dumps({'packages': {'': {'name': 'app', 'version': '0.1.0'}, 'node_modules/locked-npm': {'version': '4.5.6', 'license': 'Apache-2.0', 'dev': True, 'integrity': 'sha512-' + base64.b64encode(npm_d).decode()}}}), encoding='utf-8')
            meta = root / 'metadata.json'
            meta.write_text(json.dumps({'packages': [{'name': 'locked-rust', 'version': '1.2.3', 'source': 'registry+https://example.test', 'license': 'MIT'},
                                                     {'name': 'lua-src', 'version': '551.0.2', 'license': 'MIT'}, {'name': 'mlua', 'version': '0.12.2', 'license': 'MIT'}]}), encoding='utf-8')
            res = subprocess.run([sys.executable, str(scripts / 'build-sbom.py'), str(meta)], cwd=root, capture_output=True, text=True, check=True, env={**os.environ, 'GITHUB_REF': ''})
            inv = json.loads((root / '.artifacts/dependencies.cdx.json').read_text(encoding='utf-8'))
            comps = {e['name']: e for e in inv['components']}
            self.assertEqual((inv['metadata']['component']['version'], json.loads(res.stdout)['components']), ('9.8.7-rc.1', 5))
            self.assertEqual((comps['locked-rust']['hashes'][0]['content'], comps['locked-npm']['hashes'][0]['content']), ('ab' * 32, npm_d.hex()))
            lua = {p['name']: p['value'] for p in comps['lua-src']['properties']}
            self.assertEqual(lua['patchhub:license-path'], 'licenses/Lua-5.4-LICENSE.txt')
            self.assertIn('Lua 5.4.9', lua['patchhub:bundled-runtime'])
            sf = {p['name']: p['value'] for p in comps['patchhub-rust-installer']['properties']}
            self.assertEqual(sf['patchhub:format-manifest-sha256'], hashlib.sha256(b'installer-format').hexdigest())
            self.assertEqual(sf['patchhub:reference-license-sha256'], hashlib.sha256(lic_txt).hexdigest())
            self.assertEqual(sf['patchhub:project-license-sha256'], hashlib.sha256(proj_lic).hexdigest())
            self.assertEqual(sf['patchhub:reference-commit'], '21f5c5595a70e9284fff83476c0e307d5b92f573')
