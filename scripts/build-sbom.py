"""Create a dependency inventory from locks and the bundled Rust installer."""
import argparse, base64, hashlib, json, tomllib
from pathlib import Path
from urllib.parse import quote
from project_version import project_version

root = Path(__file__).resolve().parents[1]
_sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
p = argparse.ArgumentParser(description=__doc__)
p.add_argument('metadata'); p.add_argument('--flutter-deps'); p.add_argument('--flutter-version')
args = p.parse_args()
metadata = json.loads(Path(args.metadata).read_text(encoding='utf-8-sig'))
checksums = {(pkg['name'], pkg['version'], pkg.get('source')): pkg.get('checksum')
             for pkg in tomllib.loads((root / 'Cargo.lock').read_text(encoding='utf-8'))['package']}
components = {}


def component(eco, name, version, lic=None):
    ref = f'pkg:{eco}/{quote(name, safe="/")}@{quote(version, safe="")}'
    val = {'type': 'library', 'bom-ref': ref, 'name': name, 'version': version, 'purl': ref}
    if isinstance(lic, str) and lic:
        expr = ' OR '.join(part.strip() for part in lic.split('/'))
        val['licenses'] = [{'expression': expr}]
        if expr != lic: val['properties'] = [{'name': 'patchhub:declared-license', 'value': lic}]
    else:
        val['properties'] = [{'name': 'patchhub:license-review', 'value': 'required'}]
    return components.setdefault(ref, val)


for pkg in metadata['packages']:
    val = component('cargo', pkg['name'], pkg['version'], pkg.get('license'))
    if pkg['name'] in ('lua-src', 'mlua', 'mlua-sys'):
        n = 'Lua-5.4-LICENSE.txt' if pkg['name'] == 'lua-src' else 'mlua-MIT.txt'
        val.setdefault('properties', []).extend([{'name': 'patchhub:license-path', 'value': f'licenses/{n}'},
                                                 {'name': 'patchhub:license-sha256', 'value': _sha(root / 'scripts/licenses' / n)}])
        if pkg['name'] == 'lua-src':
            val['properties'].append({'name': 'patchhub:bundled-runtime', 'value': 'Lua 5.4.9; lua54/vendored; statically embedded; no external interpreter'})
    if cs := checksums.get((pkg['name'], pkg['version'], pkg.get('source'))):
        val['hashes'] = [{'alg': 'SHA-256', 'content': cs}]

for loc, pkg in json.loads((root / 'package-lock.json').read_text(encoding='utf-8'))['packages'].items():
    if 'node_modules/' not in loc or pkg.get('link'): continue
    val = component('npm', pkg.get('name') or loc.rsplit('node_modules/', 1)[1], pkg['version'], pkg.get('license'))
    if (integ := pkg.get('integrity', '')).startswith('sha512-'):
        val['hashes'] = [{'alg': 'SHA-512', 'content': base64.b64decode(integ[7:]).hex()}]

if args.flutter_deps:
    from flutter_sbom import flutter_components
    for item in flutter_components(root, args.flutter_deps, args.flutter_version): components[item['bom-ref']] = item

ri = component('generic', 'patchhub-rust-installer', '1', 'MIT')
ri['properties'] = [
    {'name': 'patchhub:implementation', 'value': 'Rust SF9 format library and direct parser worker; Python developer oracles are not bundled.'},
    {'name': 'patchhub:reference-commit', 'value': '21f5c5595a70e9284fff83476c0e307d5b92f573'},
]
for src, dst, pre in (('crates/installer-format/Cargo.toml', None, 'format-manifest'), ('crates/installer-worker/Cargo.toml', None, 'worker-manifest'),
                      ('LICENSE', 'LICENSE', 'project-license'), ('scripts/licenses/sfextract-MIT.txt', 'licenses/sfextract-MIT.txt', 'reference-license')):
    ri['properties'].extend([{'name': f'patchhub:{pre}-source', 'value': src}, {'name': f'patchhub:{pre}-sha256', 'value': _sha(root / src)}])
    if dst: ri['properties'].append({'name': f'patchhub:{pre}-path', 'value': dst})

output = root / '.artifacts/dependencies.cdx.json'; output.parent.mkdir(exist_ok=True)
extra = [{'name': 'patchhub:dart-lock-sha256', 'value': _sha(root / 'apps/windows-flutter/pubspec.lock')}] if args.flutter_deps else []
output.write_text(json.dumps({
    'bomFormat': 'CycloneDX', 'specVersion': '1.6', 'version': 1,
    'metadata': {'component': {'type': 'application', 'name': 'PatchHub', 'version': project_version(root)},
                 'properties': [{'name': 'patchhub:inventory-scope', 'value': 'All resolved Rust and locked npm dependencies, including build, development and target-specific packages, plus the bundled Rust installer and its reference license; Flutter/Dart when requested; no reachability analysis.'},
                                {'name': 'patchhub:cargo-lock-sha256', 'value': _sha(root / 'Cargo.lock')},
                                {'name': 'patchhub:npm-lock-sha256', 'value': _sha(root / 'package-lock.json')}] + extra},
    'components': sorted(components.values(), key=lambda i: i['bom-ref']),
}, indent=2) + '\n', encoding='utf-8')
print(json.dumps({'components': len(components), 'license_metadata_missing': [i['purl'] for i in components.values() if 'licenses' not in i], 'output': str(output)}, indent=2))
