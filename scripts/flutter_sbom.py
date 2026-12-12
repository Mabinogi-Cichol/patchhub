"""Collect resolved Flutter dependencies and their actual license texts for SBOM."""
import json
from pathlib import Path
from urllib.parse import urljoin, urlparse
from urllib.request import url2pathname

def flutter_components(root, deps_path, version_path):
    deps = json.loads(Path(deps_path).read_text(encoding='utf-8-sig'))
    ver = json.loads(Path(version_path).read_text(encoding='utf-8-sig'))
    cfg = root / 'apps/windows-flutter/.dart_tool/package_config.json'
    locs = {p['name']: Path(url2pathname(urlparse(urljoin(cfg.as_uri(), p['rootUri'])).path)) for p in json.loads(cfg.read_text(encoding='utf-8'))['packages']}
    out = []
    for pkg in deps['packages']:
        if pkg['kind'] == 'root': continue
        name, rel = pkg['name'], pkg['version']; ref = f'pkg:pub/{name}@{rel}'
        item = {'type': 'library', 'name': name, 'version': rel, 'purl': ref, 'bom-ref': ref, 'properties': [{'name': 'patchhub:dependency-source', 'value': pkg['source']}]}
        lics = sorted(p for p in locs[name].iterdir() if p.is_file() and p.name.upper().startswith(('LICENSE', 'COPYING')))
        if lics: item['licenses'] = [{'license': {'name': f'{name} {p.name}', 'text': {'contentType': 'text/plain', 'content': p.read_text(encoding='utf-8')}}} for p in lics]
        else: item['properties'].append({'name': 'patchhub:license-review', 'value': 'required; consult bundled data/flutter_assets/NOTICES.Z'})
        out.append(item)
    for name, rel in [('Flutter SDK', ver['frameworkVersion']), ('Dart SDK', ver['dartSdkVersion'])]:
        out.append({'type': 'framework', 'name': name, 'version': rel, 'bom-ref': f'flutter-runtime:{name}:{rel}',
                    'licenses': [{'license': {'name': f'BSD-3-Clause; see resources/licenses/{name.split()[0]}-LICENSE'}}]})
    return out
