"""Locale selection and host/standalone-worker integration, without Steam."""
import asyncio
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
import types
import unittest
from unittest.mock import Mock, patch

import i18n
from app_update import AppUpdate, version


class LanguageTests(unittest.TestCase):
    def tearDown(self):
        i18n.set_ui_language("en")

    def test_only_chinese_locales_select_chinese(self):
        for value in ("zh", "zh-CN", "zh_TW", "zh-Hant-HK", "schinese", "tchinese",
                      "sc_schinese", "sc_tchinese", " Chinese "):
            with self.subTest(value=value):
                self.assertEqual(i18n.set_ui_language(value), "zh")
                self.assertEqual(i18n.t("正在恢复", "Recovering"), "正在恢复")
        for value in ("en", "english", "french", "ja", "ko", "zhang", "", None, {}, 6):
            with self.subTest(value=value):
                self.assertEqual(i18n.set_ui_language(value), "en")
                self.assertEqual(i18n.t("正在恢复", "Recovering"), "Recovering")

    def test_arguments_and_literal_braces_are_preserved(self):
        name = "用户游戏 {test}"
        self.assertEqual(i18n.t("游戏：{0}", "Game: {0}", name), "Game: " + name)
        self.assertEqual(i18n.t("{}", "{}"), "{}")
        i18n.set_ui_language("zh")
        self.assertEqual(i18n.t("游戏：{0}", "Game: {0}", name), "游戏：" + name)

    def test_validation_still_fails_in_both_languages(self):
        for locale, message in (("en", "Unrecognized version"), ("zh", "无法识别版本")):
            i18n.set_ui_language(locale)
            with self.subTest(locale=locale), self.assertRaisesRegex(ValueError, message):
                version("untrusted-version")

    def test_update_state_load_error_uses_language_selected_after_host_startup(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "package.json").write_text('{"version":"0.7.4"}')
            (root / "host-v3").mkdir()
            (root / "host-v3/app-update.json").write_text("{")
            i18n.set_ui_language("en")
            service = AppUpdate(root, root)
            service.worker_dir = root / "worker"
            english = service.snapshot()["error"]
            detail = english.removeprefix("Could not read update records: ")
            self.assertNotEqual(detail, english)
            i18n.set_ui_language("zh")
            self.assertEqual(service.snapshot()["error"], "更新记录读取失败：" + detail)
            service.result = {"state": "failed", "error": "external 历史 diagnostic"}
            self.assertEqual(service.snapshot()["error"], "external 历史 diagnostic")

    def test_worker_receives_validated_display_locale(self):
        for locale in ("zh", "en"):
            with self.subTest(locale=locale), tempfile.TemporaryDirectory() as temporary:
                i18n.set_ui_language(locale)
                root = Path(temporary)
                (root / "package.json").write_text('{"version":"0.7.4"}')
                (root / "backend").mkdir()
                (root / "backend/install-decky.py").write_text("# fixture")
                service = AppUpdate(root, root)
                service.worker_dir = root / "worker"
                service.worker_dir.mkdir()
                (service.worker_dir / "result.json").write_text(json.dumps({
                    "state": "completed", "version": "v0.7.4", "restart": "failed"}))
                with patch("app_update.shutil.which", return_value="python3"), \
                     patch("app_update.subprocess.Popen", return_value=Mock(pid=123)) as popen:
                    service.start(restart_only=True, client_context=123)
                self.assertEqual(popen.call_args.kwargs["env"]["PATCHHUB_UI_LANGUAGE"], locale)


class LocaleRpcTests(unittest.IsolatedAsyncioTestCase):
    async def test_language_rpc_is_available_before_core_startup_and_during_recovery(self):
        sys.modules.setdefault("decky", types.ModuleType("decky"))
        spec = importlib.util.spec_from_file_location("i18n_test_plugin", Path(__file__).parents[1] / "main.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        plugin = module.Plugin()
        plugin._startup_ready = asyncio.Event()  # Intentionally never set.
        plugin._startup_error = RuntimeError("fixture startup failure")
        plugin._app_update_gate = True
        try:
            result = await asyncio.wait_for(plugin.set_ui_language("zh-CN"), 0.25)
            self.assertEqual(result, {"language": "zh"})
            self.assertEqual(i18n.get_ui_language(), "zh")
            self.assertNotIn("_business_calls", vars(plugin))
        finally:
            i18n.set_ui_language("en")


class StandaloneInstallerTests(unittest.TestCase):
    def test_expected_reload_disconnect_is_successful_in_both_languages(self):
        spec = importlib.util.spec_from_file_location("i18n_reload_installer", Path(__file__).parents[3] / "scripts/install-decky.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        for locale in ("zh", "en"):
            with self.subTest(locale=locale), tempfile.TemporaryDirectory() as temporary, \
                 patch.dict(module.os.environ, {"PATCHHUB_UI_LANGUAGE": locale}):
                status = Path(temporary) / "result.json"
                loader = Mock()
                loader.call.side_effect = module.InstallError(module.t("CEF 连接已断开", "CEF connection disconnected"))
                module.reload_client_ui(loader, {"status": str(status)}, "v0.7.4")
                self.assertEqual(json.loads(status.read_text())["restart"], "requested")

    def test_installer_uses_only_explicit_display_locale_and_preserves_failures(self):
        spec = importlib.util.spec_from_file_location("i18n_test_installer", Path(__file__).parents[3] / "scripts/install-decky.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        for locale, expected in (("en", "Version must be an explicit"), ("zh", "版本必须是明确的"),
                                 ("fr", "Version must be an explicit")):
            with self.subTest(locale=locale), patch.dict(module.os.environ, {"PATCHHUB_UI_LANGUAGE": locale}):
                with self.assertRaisesRegex(module.InstallError, expected):
                    module.version_tag("not-a-tag")
        with patch.dict(module.os.environ, {"LANG": "zh_CN.UTF-8"}, clear=True):
            self.assertEqual(module.t("原文", "English"), "English")


if __name__ == "__main__":
    unittest.main()
