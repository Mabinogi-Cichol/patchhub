"""Automatic source scheduling consumes Core eligibility in the runtime loop."""
import asyncio
import importlib.util
from pathlib import Path
import sys
import types
import unittest
from unittest.mock import patch

sys.modules.setdefault("decky", types.ModuleType("decky"))
spec = importlib.util.spec_from_file_location("scheduler_plugin", Path(__file__).parents[1] / "main.py")
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class FakeSources:
    def __init__(self, *batches):
        self.settings_revision = 2
        self.batches = list(batches)
        self.reloads = 0
        self.started = []
        self.active = set()

    async def reload_snapshot(self):
        index = min(self.reloads, len(self.batches) - 1)
        self.reloads += 1
        return {"settings_revision": self.settings_revision,
                "automatic_updates": {"periodic": self.batches[index]}}

    def has_active_source_task(self, source_id):
        return source_id in self.active

    def start_update_source(self, source_id, force):
        self.started.append((source_id, force))


def plugin_with(sources):
    plugin = module.Plugin()
    plugin.sources = sources
    return plugin


class SchedulerTests(unittest.IsolatedAsyncioTestCase):
    async def test_eligibility_is_consumed_each_check_and_active_tasks_are_skipped(self):
        sources = FakeSources([{"source_id": "busy", "force": False}, {"source_id": "due", "force": False}], [])
        sources.active.add("busy")
        plugin = plugin_with(sources)
        self.assertEqual(await plugin._check_due_sources(), ["due"])
        self.assertEqual(await plugin._check_due_sources(), [])
        self.assertEqual(sources.started, [("due", False)])

    async def test_runtime_loop_checks_immediately_then_waits_sixty_seconds(self):
        sources = FakeSources([{"source_id": "due", "force": False}])
        plugin = plugin_with(sources)
        waits = []
        async def fake_sleep(seconds):
            waits.append(seconds)
            raise asyncio.CancelledError()
        with patch.object(module.asyncio, "sleep", new=fake_sleep):
            with self.assertRaises(asyncio.CancelledError):
                await plugin._scheduler_loop()
        self.assertEqual(sources.reloads, 1)
        self.assertEqual(sources.started, [("due", False)])
        self.assertEqual(waits, [60])

    async def test_core_failure_keeps_the_loop_alive(self):
        class FailingSources(FakeSources):
            async def reload_snapshot(self):
                if not self.started:
                    self.started.append(("failed-once", False))
                    raise RuntimeError("core_process_failed")
                return {"settings_revision": self.settings_revision,
                        "automatic_updates": {"periodic": [{"source_id": "due", "force": False}]}}
        sources = FailingSources()
        plugin = plugin_with(sources)
        waits = []
        async def fake_sleep(seconds):
            waits.append(seconds)
            if len(waits) == 2:
                raise asyncio.CancelledError()
        with patch.object(module.asyncio, "sleep", new=fake_sleep), self.assertLogs(level="WARNING"):
            with self.assertRaises(asyncio.CancelledError):
                await plugin._scheduler_loop()
        self.assertEqual(waits, [60, 60])
        self.assertEqual(sources.started, [("failed-once", False), ("due", False)])

    async def test_settings_change_rejects_late_periodic_eligibility(self):
        class LateSources(FakeSources):
            async def reload_snapshot(self):
                snapshot = await super().reload_snapshot()
                self.settings_revision += 1
                return snapshot
        sources = LateSources([{"source_id": "disabled-during-read", "force": False}])
        self.assertEqual(await plugin_with(sources)._check_due_sources(), [])
        self.assertEqual(sources.started, [])


if __name__ == "__main__":
    unittest.main()
