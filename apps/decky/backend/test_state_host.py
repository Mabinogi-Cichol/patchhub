import os, tempfile, unittest
from pathlib import Path
from unittest.mock import patch
from state_host import prepare_host_state, clean_orphan_uploads

class HostStateTests(unittest.TestCase):
    def test_cleans_7z_uploads_only_for_valid_ids(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); uploads = root / "host-v3/remote-uploads"; uploads.mkdir(parents=True)
            archive = uploads / "01234567-89ab-4cde-8fab-0123456789ab.7z"
            unrelated = uploads / "not-a-uuid.7z"
            archive.touch(); unrelated.touch()
            with patch("state_host.Path.glob", return_value=[]):
                self.assertTrue(clean_orphan_uploads(root))
            self.assertFalse(archive.exists())
            self.assertTrue(unrelated.exists())

    def test_idempotent_and_validation(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp); root = home / ".local/share/patchhub"; host = prepare_host_state(root, home)
            old = root / "publisher"; old.mkdir(); (old / "journal.sqlite").write_bytes(b"corrupt")
            cfg = root / "sources/rust-v1/settings.json"; cfg.parent.mkdir(parents=True); cfg.write_bytes(b"rust")
            self.assertEqual(prepare_host_state(root, home), host)
            self.assertEqual((cfg.read_bytes(), (old / "journal.sqlite").read_bytes()), (b"rust", b"corrupt"))
            self.assertFalse((host / "tasks.json").exists() or (root / "installer").exists())
            with self.assertRaisesRegex(ValueError, "invalid_state_path"): prepare_host_state(home / "other", home)

    @unittest.skipUnless(hasattr(os, "geteuid"), "Unix identity boundary")
    def test_rejects_wrong_uid_without_chown(self):
        with tempfile.TemporaryDirectory() as tmp, patch("state_host.os.chown") as chown:
            with self.assertRaisesRegex(ValueError, "state_owner_mismatch"):
                prepare_host_state(Path(tmp) / ".local/share/patchhub", tmp, os.getuid() + 1, os.getgid())
            chown.assert_not_called()

    def test_linked_parent_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            home, target = Path(tmp) / "home", Path(tmp) / "other"; home.mkdir(); target.mkdir()
            try: (home / ".local").symlink_to(target, target_is_directory=True)
            except OSError: self.skipTest("symlink permission unavailable")
            with self.assertRaisesRegex(ValueError, "linked_state_path"):
                prepare_host_state(home / ".local/share/patchhub", home)
            self.assertFalse((target / "share").exists())
