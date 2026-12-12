"""Backend-owned plugin settings persisted as an atomic JSON document."""
import json, os, uuid
from pathlib import Path

MAX_SETTINGS_BYTES = 64 * 1024
DEFAULT_AUTO_CLEANUP = True
_no_links = lambda path: all(not p.is_symlink() and not (hasattr(p, "is_junction") and p.is_junction()) for p in (path, *path.parents))


def _write_json(path, data):
    if not _no_links(path): raise ValueError("linked_settings_path")
    path.parent.mkdir(parents=True, mode=0o700, exist_ok=True)
    if not _no_links(path.parent): raise ValueError("linked_settings_path")
    temp = path.with_name(f"{path.name}.{uuid.uuid4().hex}.tmp")
    try:
        with os.fdopen(os.open(temp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w", encoding="utf-8") as s:
            json.dump(data, s, ensure_ascii=False, indent=2); s.flush()
            if hasattr(os, "geteuid") and os.geteuid() == 0:
                owner = path.parent.stat()
                if owner.st_uid == 0: raise ValueError("state_owner_mismatch")
                os.fchown(s.fileno(), owner.st_uid, owner.st_gid)
            os.fsync(s.fileno())
        os.replace(temp, path)
    finally:
        temp.unlink(missing_ok=True)


class Settings:
    def __init__(self, state_dir):
        self.path, self.auto_cleanup, self.diagnostics = Path(state_dir).absolute() / "settings.json", DEFAULT_AUTO_CLEANUP, []
        self._load()

    def _load(self):
        try:
            if not self.path.exists(): return
            if not _no_links(self.path) or not self.path.is_file() or self.path.stat().st_size > MAX_SETTINGS_BYTES:
                raise ValueError("invalid_settings")
            data = json.loads(self.path.read_text(encoding="utf-8"))
            ac = data.get("auto_cleanup", DEFAULT_AUTO_CLEANUP)
            if not isinstance(ac, bool): raise ValueError("invalid_settings")
            self.auto_cleanup = ac
            if data.get("schema_version") != 4 or set(data) != {"schema_version", "auto_cleanup"}: self._save()
        except (OSError, ValueError, json.JSONDecodeError):
            self.auto_cleanup = DEFAULT_AUTO_CLEANUP
            self.diagnostics.append({"code": "settings_unavailable", "path": str(self.path)})

    def _save(self): _write_json(self.path, {"schema_version": 4, "auto_cleanup": self.auto_cleanup})
    def snapshot(self): return {"schema_version": 4, "auto_cleanup": self.auto_cleanup}
    def set_auto_cleanup(self, enabled):
        if not isinstance(enabled, bool): raise ValueError("invalid_settings")
        self.auto_cleanup = enabled; self._save()
