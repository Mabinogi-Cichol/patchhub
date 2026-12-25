import json, tempfile, unittest
from pathlib import Path
from plugin_settings import Settings

class SettingsTests(unittest.TestCase):
    def test_settings_round_trip_migration_and_invalid(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); path = root / "settings.json"
            s = Settings(root)
            self.assertEqual(s.snapshot(), {"schema_version": 4, "auto_cleanup": True, "locale": "auto"})
            s.set_auto_cleanup(False); self.assertFalse(Settings(root).auto_cleanup)
            for raw in ({"schema_version": 1, "auto_cleanup": False, "keep_backups": True},
                        {"schema_version": 3, "auto_cleanup": False, "legacy_engine": "python"},
                        {"schema_version": 4, "auto_cleanup": False}):
                path.write_text(json.dumps(raw)); s = Settings(root)
                self.assertEqual((s.snapshot(), json.loads(path.read_text())), ({"schema_version": 4, "auto_cleanup": False, "locale": "auto"}, s.snapshot()))
            for bad in ("broken", json.dumps({"auto_cleanup": "yes"}), json.dumps({"locale": "fr"})):
                path.write_text(bad); s = Settings(root)
                self.assertTrue(s.auto_cleanup); self.assertEqual(s.diagnostics[0]["code"], "settings_unavailable")
            with self.assertRaisesRegex(ValueError, "invalid_settings"): Settings(root).set_auto_cleanup(1)

    def test_locale_round_trip_and_invalid_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            s = Settings(tmp)
            s.set_auto_cleanup(False)
            for locale in ("zh-CN", "zh-TW", "en", "ja", "auto"):
                s.set_locale(locale)
                self.assertEqual(Settings(tmp).snapshot(), {"schema_version": 4, "auto_cleanup": False, "locale": locale})
            before = s.path.read_bytes()
            for invalid in ("fr", "zh-cn", "", None, [], True):
                with self.subTest(invalid=invalid), self.assertRaisesRegex(ValueError, "invalid_settings"):
                    s.set_locale(invalid)
            self.assertEqual(s.locale, "auto")
            self.assertEqual(s.path.read_bytes(), before)
            s.set_locale("ja")
            s.set_auto_cleanup(True)
            self.assertEqual(Settings(tmp).locale, "ja")
