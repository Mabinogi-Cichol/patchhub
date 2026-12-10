"""Trusted host state directories; never reads legacy caches or journals."""
import os, stat, uuid
from pathlib import Path


def _plain(path):
    for item in (path, *path.parents):
        if item.is_symlink() or (hasattr(item, "is_junction") and item.is_junction()):
            raise ValueError("linked_state_path")
        if item.exists() and not item.is_dir():
            raise ValueError("invalid_state_path")


def prepare_host_state(state_dir, user_home, run_uid=None, run_gid=None):
    home, root = Path(user_home).absolute(), Path(state_dir).absolute()
    if root != home / ".local/share/patchhub": raise ValueError("invalid_state_path")
    _plain(root)
    if not home.is_dir(): raise ValueError("invalid_user_home")
    euid = os.geteuid() if hasattr(os, "geteuid") else None
    uid = run_uid if run_uid is not None else euid
    if euid == 0 and (uid is None or uid == 0 or run_gid is None): raise ValueError("unprivileged_user_required")
    if uid is not None and home.stat().st_uid != uid: raise ValueError("state_owner_mismatch")
    for d in (home / ".local", home / ".local/share", root, root / "host-v3", root / "host-v3/remote-uploads"):
        _plain(d)
        created = False
        try: d.mkdir(mode=0o700); created = True
        except FileExistsError:
            if not d.is_dir(): raise ValueError("invalid_state_path") from None
        if created and euid == 0: os.chown(d, uid, run_gid, follow_symlinks=False)
        obs = d.stat()
        if uid is not None and obs.st_uid != uid: raise ValueError("state_owner_mismatch")
        if stat.S_IMODE(obs.st_mode) & 0o700 != 0o700: raise ValueError("state_permissions_invalid")
    return root / "host-v3"


def clean_orphan_uploads(state_dir):
    directory = state_dir / "host-v3/remote-uploads"
    _plain(directory)
    if not directory.is_dir(): return True
    leftovers = []
    with os.scandir(directory) as entries:
        for e in entries:
            name, _, suffix = e.name.rpartition(".")
            if suffix not in ("partial", "exe", "zip") or not e.is_file(follow_symlinks=False): continue
            try: valid = str(uuid.UUID(name, version=4)) == name
            except ValueError: valid = False
            if valid: leftovers.append(Path(e.path))
    if not leftovers: return True
    for proc in Path("/proc").glob("[0-9]*/comm"):
        try:
            if proc.read_bytes().strip() in (b"patchhub-core", b"patchhub-worker"): return False
        except (FileNotFoundError, ProcessLookupError): continue
    for p in leftovers: p.unlink(missing_ok=True)
    return True
