"""Thin host controller delegating LAN remote HTTP serving to patchhub-core."""
import asyncio, ipaddress, json, logging, socket, struct
from pathlib import Path
from state_host import clean_orphan_uploads

PREFERRED_PORT = 47625
ASSETS = ("index.html", "app.js", "style.css")
_LOG = logging.getLogger(__name__)


def local_ipv4_addresses():
    import fcntl
    addresses = {}
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as channel:
        for _, name in socket.if_nameindex():
            try:
                value = fcntl.ioctl(channel.fileno(), 0x8915, struct.pack("256s", name.encode()))
            except OSError:
                continue
            address = ipaddress.IPv4Address(value[20:24])
            if not address.is_loopback and not address.is_unspecified:
                physical = (Path("/sys/class/net") / name / "device").exists()
                addresses[str(address)] = physical or addresses.get(str(address), False)
    return sorted(addresses, key=lambda addr: (not addresses[addr], addr))


class RemoteServer:
    def __init__(self, plugin, assets):
        self.plugin = plugin
        self.assets = Path(assets)
        self._proc = self._reader = self._url = self._key = None
        self._lifecycle = asyncio.Lock()
        self._pending, self._next_id = {}, 0

    def status(self):
        return {"enabled": self._proc is not None and self._url is not None,
                "addresses": local_ipv4_addresses(), "url": self._url, "access_key": self._key}

    def recover_uploads(self):
        try:
            clean_orphan_uploads(self.plugin.bridge.state_dir)
        except (OSError, ValueError):
            _LOG.exception("remote_upload_recovery_failed")

    async def _spawn(self):
        bridge = self.plugin.bridge
        proc = await asyncio.create_subprocess_exec(
            str(bridge.binary), "remote-serve",
            stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL,
            env=getattr(bridge, "process_env", None), **getattr(bridge, "process_identity", {}),
        )
        self._proc = proc
        self._reader = asyncio.create_task(self._read_loop(proc))
        return proc

    async def _read_loop(self, proc):
        try:
            while raw := await proc.stdout.readline():
                msg = json.loads(raw.decode("utf-8"))
                req_id = msg.get("id")
                if isinstance(req_id, int) and (fut := self._pending.pop(req_id, None)) and not fut.done():
                    fut.set_result(msg)
                elif msg.get("event") == "install_changed" and hasattr(self.plugin, "_installation_changed"):
                    self.plugin._installation_changed()
        except Exception:
            pass
        finally:
            for fut in self._pending.values():
                if not fut.done():
                    fut.set_exception(RuntimeError("remote_closed"))
            self._pending.clear()
            if self._proc is proc:
                self._proc = self._url = self._key = None

    async def _send(self, cmd):
        proc = self._proc or await self._spawn()
        self._next_id += 1
        req_id = self._next_id
        fut = asyncio.get_running_loop().create_future()
        self._pending[req_id] = fut
        proc.stdin.write((json.dumps({**cmd, "id": req_id}) + "\n").encode("utf-8"))
        await proc.stdin.drain()
        resp = await fut
        if not resp.get("ok"):
            err = resp.get("error") or {}
            code, detail = err.get("code", "remote_failed"), err.get("detail")
            raise RuntimeError(f"{code}: {detail}" if detail and detail != code else code)
        return resp.get("result") or {}

    async def start(self, address):
        async with self._lifecycle:
            if self._proc is not None and self._url is not None:
                return self.status()
            if not isinstance(address, str) or address not in local_ipv4_addresses():
                raise ValueError("invalid_remote_address")
            for name in ASSETS:
                if not (self.assets / name).is_file():
                    raise FileNotFoundError(f"remote_asset_missing: {name}")
            state_dir = getattr(self.plugin.bridge, "state_dir", None)
            res = await self._send({
                "cmd": "start", "address": address, "assets_dir": str(self.assets),
                "host": {"roots": [], "state_dir": str(state_dir) if state_dir else None, "platform": "steamos"},
            })
            self._url, self._key = res.get("url"), res.get("access_key")
            return self.status()

    def abort_receive(self):
        if self._proc is not None and self._proc.stdin is not None and not self._proc.stdin.is_closing():
            self._proc.stdin.write(b'{"cmd":"abort_receive"}\n')
        return None

    async def stop(self):
        async with self._lifecycle:
            proc, reader = self._proc, self._reader
            self._proc = self._reader = self._url = self._key = None
            if proc is not None:
                try:
                    if proc.stdin and not proc.stdin.is_closing():
                        proc.stdin.write(b'{"cmd":"stop"}\n')
                        await proc.stdin.drain()
                        proc.stdin.close()
                except OSError:
                    pass
                try:
                    await asyncio.wait_for(proc.wait(), timeout=2.0)
                except asyncio.TimeoutError:
                    proc.kill()
                    await proc.wait()
            if reader is not None:
                reader.cancel()
                await asyncio.gather(reader, return_exceptions=True)
            return self.status()
