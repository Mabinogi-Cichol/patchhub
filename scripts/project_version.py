"""Read the application version and synchronize tool-required version fields."""
import argparse, json, os, re, tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SEMVER_RE = re.compile(r'(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?')


def parse_semver(version):
    m = SEMVER_RE.fullmatch(version) if isinstance(version, str) else None
    if not m or (m[4] and any(p.isdigit() and len(p) > 1 and p[0] == '0' for p in m[4].split('.'))):
        raise ValueError('Cargo.toml workspace.package.version must be a valid SemVer')
    return tuple(int(m[i]) for i in (1, 2, 3))


def project_version(root=ROOT):
    version = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']['package']['version']
    parse_semver(version)
    tag = os.environ.get('GITHUB_REF', '')
    if tag.startswith('refs/tags/') and tag != f'refs/tags/v{version}':
        raise ValueError(f'Release Tag differs from application version: expected v{version}, got {tag}')
    return version


def flutter_version(version): return version if '+' in version else f'{version}+1'


def _updates(root, version):
    updates = []
    for rel, fields in (
        ('apps/decky/package.json', [(('version',), version), (('dependencies', '@patchhub/ui'), version)]),
        ('packages/ui/package.json', [(('version',), version)]),
        ('package-lock.json', [(('packages', 'apps/decky', 'version'), version),
                               (('packages', 'apps/decky', 'dependencies', '@patchhub/ui'), version),
                               (('packages', 'packages/ui', 'version'), version)]),
    ):
        data, diffs = json.loads((root / rel).read_text(encoding='utf-8')), []
        for keys, expected in fields:
            parent = data
            for k in keys[:-1]: parent = parent[k]
            if parent[keys[-1]] != expected:
                diffs.append(f'{rel} {"/".join(keys)}: {parent[keys[-1]]!r} -> {expected!r}')
                parent[keys[-1]] = expected
        if diffs: updates.append((rel, json.dumps(data, ensure_ascii=False, indent=2) + '\n', diffs))

    rel = 'apps/windows-flutter/pubspec.yaml'
    content = (root / rel).read_text(encoding='utf-8')
    if not (m := re.search(r'(?m)^(version:\s*)([^\s#]+)', content)):
        raise ValueError(f'{rel}: missing application version')
    exp = flutter_version(version)
    if m[2] != exp:
        updates.append((rel, content[:m.start(2)] + exp + content[m.end(2):], [f'{rel} version: {m[2]!r} -> {exp!r}']))

    ws = tomllib.loads((root / 'Cargo.toml').read_text(encoding='utf-8'))['workspace']
    members = {tomllib.loads((root / mem / 'Cargo.toml').read_text(encoding='utf-8'))['package']['name'] for mem in ws['members']}
    rel = 'Cargo.lock'
    blocks = re.split(r'(?m)(?=^\[\[package\]\])', (root / rel).read_text(encoding='utf-8'))
    found, diffs = set(), []
    for idx, block in enumerate(blocks):
        if not block.startswith('[[package]]'): continue
        pkg = tomllib.loads(block)['package'][0]
        if pkg['name'] not in members or 'source' in pkg: continue
        found.add(pkg['name'])
        if pkg['version'] != version:
            blocks[idx] = re.sub(r'(?m)^(version\s*=\s*)("[^"\n]*"|\x27[^\x27\n]*\x27)', lambda m: m[1] + json.dumps(version), block, count=1)
            diffs.append(f'{rel} {pkg["name"]}: {pkg["version"]!r} -> {version!r}')
    if found != members:
        raise ValueError(f'Cargo.lock missing workspace packages: {", ".join(sorted(members - found))}')
    if diffs: updates.append((rel, ''.join(blocks), diffs))
    return updates


def synchronize(root=ROOT):
    updates = _updates(root, project_version(root))
    for rel, content, _ in updates: (root / rel).write_text(content, encoding='utf-8', newline='\n')
    return [rel for rel, _, _ in updates]


def check(root=ROOT):
    version = project_version(root)
    diffs = [d for _, _, fields in _updates(root, version) for d in fields]
    if diffs: raise ValueError('Version fields are out of sync; run python scripts/project_version.py --sync:\n' + '\n'.join(diffs))
    return version


def set_version(version, root=ROOT):
    parse_semver(version)
    cargo = root / 'Cargo.toml'
    content = cargo.read_text(encoding='utf-8')
    if not (sm := re.search(r'(?ms)^\[workspace\.package\]\s*.*?(?=^\[|\Z)', content)):
        raise ValueError('Cargo.toml: missing [workspace.package] section')
    sec = sm.group(0)
    if not (vm := re.search(r'(?m)^(version\s*=\s*)("[^"\n]*"|\x27[^\x27\n]*\x27)', sec)):
        raise ValueError('Cargo.toml: missing workspace.package.version')
    cargo.write_text(content[:sm.start()] + sec[:vm.start(2)] + json.dumps(version) + sec[vm.end(2):] + content[sm.end():], encoding='utf-8', newline='\n')
    changed = synchronize(root); check(root)
    return version, ['Cargo.toml'] + changed


def bump_version(part, root=ROOT):
    maj, mn, pat = parse_semver(project_version(root))
    nxt = {'major': f'{maj + 1}.0.0', 'minor': f'{maj}.{mn + 1}.0', 'patch': f'{maj}.{mn}.{pat + 1}'}.get(part)
    if not nxt: raise ValueError(f'Unsupported bump part: {part}')
    return set_version(nxt, root)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    g = p.add_mutually_exclusive_group()
    g.add_argument('--sync', action='store_true'); g.add_argument('--check', action='store_true')
    g.add_argument('--set', metavar='VERSION'); g.add_argument('--bump', choices=('major', 'minor', 'patch'))
    a = p.parse_args()
    try:
        if a.sync: ch = synchronize(); print('Synchronized versions: ' + (', '.join(ch) if ch else 'already current'))
        elif a.check: print(f'Version fields match {check()}')
        elif a.set: v, ch = set_version(a.set); print(f'Updated version to {v}: ' + ', '.join(ch))
        elif a.bump: v, ch = bump_version(a.bump); print(f'Bumped version to {v}: ' + ', '.join(ch))
        else: print(project_version())
    except (ValueError, KeyError, OSError) as err: p.exit(1, f'{err}\n')


if __name__ == '__main__': main()
