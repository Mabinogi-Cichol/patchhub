"""Thin controller tests for Decky RemoteServer delegating to patchhub-core."""
import asyncio, tempfile, types, unittest
from pathlib import Path
from unittest.mock import AsyncMock, patch
from remote_server import RemoteServer, local_ipv4_addresses


class RemoteServerTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        for name in ("index.html", "app.js", "style.css"):
            (self.root / name).write_text(f"asset:{name}", encoding="utf-8")
        self.plugin = types.SimpleNamespace(
            bridge=types.SimpleNamespace(binary=Path("/bin/true"), state_dir=self.root / "state", process_identity={}),
            _installation_changed=lambda: None,
        )
        self.server = RemoteServer(self.plugin, self.root)

    async def test_address_and_asset_validation(self):
        with patch("remote_server.local_ipv4_addresses", return_value=["127.0.0.1"]):
            with self.assertRaisesRegex(ValueError, "invalid_remote_address"):
                await self.server.start("0.0.0.0")
            (self.root / "app.js").unlink()
            with self.assertRaisesRegex(FileNotFoundError, "remote_asset_missing"):
                await self.server.start("127.0.0.1")

    async def test_start_status_and_stop_delegate_to_core_command(self):
        sent = []

        async def fake_send(cmd):
            sent.append(cmd)
            if cmd["cmd"] == "start":
                self.server._proc = types.SimpleNamespace(stdin=None, wait=AsyncMock(), kill=lambda: None)
                return {"enabled": True, "url": "http://127.0.0.1:47625", "access_key": "123456"}
            return {"enabled": False, "url": None, "access_key": None}

        with patch("remote_server.local_ipv4_addresses", return_value=["127.0.0.1"]), \
             patch.object(self.server, "_send", side_effect=fake_send):
            status = await self.server.start("127.0.0.1")
            self.assertEqual(status, {"enabled": True, "addresses": ["127.0.0.1"], "url": "http://127.0.0.1:47625", "access_key": "123456"})
            self.assertEqual(sent[0]["cmd"], "start")
            self.assertEqual(sent[0]["address"], "127.0.0.1")
            self.assertEqual(sent[0]["host"]["platform"], "steamos")
            # Idempotent start while already enabled
            self.assertEqual(await self.server.start("127.0.0.1"), status)
            self.assertEqual(len(sent), 1)
            stopped = await self.server.stop()
            self.assertEqual(stopped, {"enabled": False, "addresses": ["127.0.0.1"], "url": None, "access_key": None})

    def test_local_ipv4_prefers_physical_interfaces(self):
        ifaces = [(1, "lo"), (2, "tailscale0"), (3, "wlan0")]
        ips = {b"lo": b"\x7f\x00\x00\x01", b"tailscale0": b"\x64\x40\x00\x01", b"wlan0": b"\xc0\xa8\x01\x09"}

        def fake_ioctl(_fd, _req, buf):
            name = buf.split(b"\x00", 1)[0]
            return b"\x00" * 20 + ips[name] + b"\x00" * 232

        with patch("socket.if_nameindex", return_value=ifaces), \
             patch("fcntl.ioctl", side_effect=fake_ioctl), \
             patch.object(Path, "exists", lambda p: "wlan0" in str(p)):
            self.assertEqual(local_ipv4_addresses(), ["192.168.1.9", "100.64.0.1"])
