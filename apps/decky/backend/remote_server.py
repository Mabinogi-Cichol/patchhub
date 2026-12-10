"""Session-scoped LAN source management and patch installation."""
import asyncio, errno, hmac, ipaddress, json, logging, os, secrets, socket, struct, uuid
from collections import Counter
from pathlib import Path
from bridge import CoreError
from source_service import TERMINAL
from state_host import clean_orphan_uploads

PREFERRED_PORT = 47625
ASSETS = {"/": "index.html", "/index.html": "index.html", "/app.js": "app.js", "/style.css": "style.css"}
CSP = "default-src 'self'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'"
_NOT_FOUND = {"not_found", "task_not_found", "game_not_found"}
_CONFLICT = {"installer_busy", "app_closing", "plugin_update_in_progress", "source_task_running", "remote_closed"}
_INSTALL_PROGRESS_KEYS = ("stage", "bytes_done", "total_bytes", "files_done", "total_files")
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
        self._runner = self._url = self._key = self._last_pin = self._installation = self._receiving = None
        self._lifecycle = asyncio.Lock()
        self._tasks, self._install_tasks, self._games = set(), set(), {}
        self._stale_uploads_checked = False

    def status(self):
        return {"enabled": self._runner is not None, "addresses": local_ipv4_addresses(),
                "url": self._url, "access_key": self._key}

    def recover_uploads(self):
        try:
            self._stale_uploads_checked = clean_orphan_uploads(self.plugin.bridge.state_dir)
        except (OSError, ValueError):
            _LOG.exception("remote_upload_recovery_failed")

    async def start(self, address):
        from aiohttp import web
        async with self._lifecycle:
            if self._runner is not None:
                return self.status()
            if not isinstance(address, str) or address not in local_ipv4_addresses():
                raise ValueError("invalid_remote_address")
            for name in dict.fromkeys(ASSETS.values()):
                if not (self.assets / name).is_file():
                    raise FileNotFoundError(f"remote_asset_missing: {name}")
            app = web.Application(client_max_size=0)
            app.router.add_route("*", "/{path:.*}", self._handle)
            runner = web.AppRunner(app)
            await runner.setup()
            try:
                site = web.TCPSite(runner, address, PREFERRED_PORT)
                try:
                    await site.start()
                except OSError as failure:
                    if failure.errno != errno.EADDRINUSE:
                        raise
                    await site.stop()
                    await web.TCPSite(runner, address, 0).start()
            except BaseException:
                await runner.cleanup()
                raise
            self._url = f"http://{address}:{runner.addresses[0][1]}"
            while (pin := secrets.randbelow(1_000_000)) == self._last_pin:
                pass
            self._last_pin, self._key, self._runner = pin, f"{pin:06d}", runner
            return self.status()

    def abort_receive(self):
        if self._receiving is not None:
            self._receiving.cancel()
        return self._receiving

    async def stop(self):
        async with self._lifecycle:
            runner, self._runner, self._url, self._key = self._runner, None, None, None
            self.abort_receive()
            if runner is not None:
                await runner.cleanup()
            self._tasks.clear()
            self._install_tasks.clear()
            self._games.clear()
            self._installation = None
            return self.status()

    async def _handle(self, request):
        from aiohttp import web
        err = lambda status, code, detail=None: web.json_response({"code": code, "detail": detail or code}, status=status)
        if self._url is None or request.headers.get("Host") != self._url.removeprefix("http://"):
            return err(403, "invalid_host")
        headers = {"Cache-Control": "no-store", "X-Content-Type-Options": "nosniff", "Content-Security-Policy": CSP}
        if not request.path.startswith("/api/"):
            name = ASSETS.get(request.path)
            if request.method not in ("GET", "HEAD") or name is None:
                return err(404, "not_found")
            asset = self.assets / name
            if name == "index.html":
                nonce = secrets.token_urlsafe(18)
                headers["Content-Security-Policy"] = CSP.replace("style-src 'self'", f"style-src 'self' 'nonce-{nonce}'")
                return web.Response(text=asset.read_text(encoding="utf-8").replace("__PATCHHUB_STYLE_NONCE__", nonce, 1),
                                    content_type="text/html", headers=headers)
            return web.FileResponse(asset, headers=headers)
        if not hmac.compare_digest(request.headers.get("Authorization", "").encode(), f"Bearer {self._key}".encode()):
            return err(401, "unauthorized")
        if request.method not in ("GET", "HEAD") and request.headers.get("Origin") != self._url:
            return err(403, "invalid_origin")
        try:
            parts = request.path.split("/")
            if request.method == "POST" and len(parts) == 5 and parts[2] == "games" and parts[4] == "installations":
                return web.json_response(await self._upload(request, parts[3]), status=202, headers=headers)
            if request.method == "GET" and request.path == "/api/games/artwork":
                return web.json_response(await self._game_artwork(request.query.getall("appids", [])), headers=headers)
            data = {}
            if request.method in ("POST", "PUT") and request.can_read_body:
                if request.content_type != "application/json" or not isinstance(data := await request.json(), dict):
                    return err(400, "invalid_request")
            return web.json_response(await self._dispatch(request.method, request.path, data), headers=headers)
        except (json.JSONDecodeError, UnicodeError):
            return err(400, "invalid_request")
        except CoreError as failure:
            return err(400, failure.code, failure.detail)
        except (ValueError, RuntimeError) as failure:
            code, sep, detail = str(failure).partition(": ")
            status = 404 if code in _NOT_FOUND else 409 if code in _CONFLICT else 400
            return err(status, code, detail if sep else None)
        except OSError as failure:
            full = failure.errno == errno.ENOSPC
            return err(507 if full else 500, "upload_storage_full" if full else "storage_error", str(failure))

    def _check_install_available(self):
        if getattr(self.plugin, "_closing", False):
            raise RuntimeError("app_closing")
        if getattr(self.plugin, "_app_update_gate", False):
            raise RuntimeError("plugin_update_in_progress")
        if self.plugin.tasks.busy():
            raise RuntimeError("installer_busy")

    async def _upload(self, request, game_id):
        if game_id not in self._games:
            raise ValueError("game_not_found")
        fmt, submission = request.headers.get("X-Patch-Format"), request.headers.get("X-Submission-Id", "")
        try:
            valid_sub = str(uuid.UUID(submission, version=4)) == submission
        except ValueError:
            valid_sub = False
        if request.content_type != "application/octet-stream" or fmt not in ("exe", "zip") or not valid_sub:
            raise ValueError("invalid_request")
        if self._receiving is not None:
            raise RuntimeError("installer_busy")
        self._check_install_available()
        self._receiving, session = asyncio.current_task(), self._key
        game, instance = self._games[game_id]
        record = self._installation = {"submission_id": submission, "game": game, "format": fmt, "state": "receiving"}
        upload_id = str(uuid.uuid4())
        directory = self.plugin.bridge.state_dir / "host-v3/remote-uploads"
        partial, final, accepted = directory / f"{upload_id}.partial", directory / f"{upload_id}.{fmt}", False
        try:
            from aiohttp import ClientPayloadError
            if not self._stale_uploads_checked:
                self._stale_uploads_checked = clean_orphan_uploads(self.plugin.bridge.state_dir)
            with partial.open("xb") as output:
                if identity := self.plugin.bridge.process_identity:
                    os.fchown(output.fileno(), identity["user"], identity["group"])
                received = 0
                try:
                    async for chunk in request.content.iter_chunked(256 * 1024):
                        output.write(chunk)
                        received += len(chunk)
                except (ClientPayloadError, ConnectionResetError) as failure:
                    raise ValueError("upload_incomplete") from failure
            if received == 0 or (request.content_length is not None and received != request.content_length) or self._key != session or self._runner is None:
                raise ValueError("upload_incomplete")
            self._check_install_available()
            partial.rename(final)
            receipt = self.plugin._start_remote_install(instance, upload_id, fmt, final)
            self._install_tasks.intersection_update(self.plugin.tasks.tasks)
            self._install_tasks.add(receipt["task_id"])
            record.update(state="started", task_id=receipt["task_id"])
            accepted = True
            return receipt
        except BaseException as failure:
            code = str(failure).split(": ", 1)[0] if isinstance(failure, (ValueError, RuntimeError)) else "upload_incomplete"
            if isinstance(failure, OSError):
                code = "upload_storage_full" if failure.errno == errno.ENOSPC else "storage_error"
            record.update(state="upload_failed", error={"code": code, "detail": code})
            raise
        finally:
            try:
                if not accepted:
                    partial.unlink(missing_ok=True)
                    final.unlink(missing_ok=True)
            except OSError:
                _LOG.exception("remote_upload_cleanup_failed")
            finally:
                self._receiving = None

    async def _list_games(self):
        session = self._key
        report = await self.plugin.bridge.scan()
        if self._key != session or self._runner is None:
            raise RuntimeError("remote_closed")
        rows = [row["game"] for row in report["installs"] if row["game"]["availability"] == "installed"]
        counts = Counter(g["appid"] for g in rows)
        existing = {instance: key for key, (_, instance) in self._games.items()}
        games = {}
        for g in rows:
            inst = g["instance_id"]
            gid = existing.get(inst) or str(uuid.uuid4())
            item = {"game_id": gid, "appid": g["appid"], "name": (g.get("localized_name") or "").strip() or g["name"]}
            if counts[g["appid"]] > 1:
                item["library"] = g["library_path"]
            games[gid] = (item, inst)
        self._games = games
        return {"games": [item for item, _ in games.values()]}

    async def _game_artwork(self, query):
        if len(query) != 1 or not query[0]:
            raise ValueError("invalid_request")
        allowed = {game["appid"] for game, _ in self._games.values()}
        appids = {}
        for value in query[0].split(","):
            if not value.isascii() or not value.isdecimal():
                raise ValueError("invalid_request")
            if (appid := int(value)) not in allowed:
                raise ValueError("game_not_found")
            appids[appid] = None
        session = self._key
        result = await self.plugin.bridge.call_sync("steam_library_artwork", {"appids": list(appids)})
        if self._key != session or self._runner is None:
            raise RuntimeError("remote_closed")
        return result

    @staticmethod
    def _task_snapshot(task, install=False):
        progress = {k: task[k] for k in _INSTALL_PROGRESS_KEYS} if install else task["progress"]
        err = {"code": task["error"], "detail": task.get("error_detail") or task["error"]} if task["error"] else None
        return {"task_id": task["task_id"], "running": task["state"] not in TERMINAL,
                "cancel_requested": task["state"] in ("cancelling", "cancelled"),
                "progress": progress, "result": task["result"], "error": err, "control_error": None}

    def _remember_task(self, task):
        self._tasks.intersection_update(item["task_id"] for item in self.plugin.sources.task_status())
        self._tasks.add(task["task_id"])
        return task["task_id"]

    async def _import(self, code, source_id=None):
        if not isinstance(code, str):
            raise ValueError("invalid_request")
        result = await self.plugin.import_script_source(code, source_id)
        if source_id is None and result["rule"]["role"] == "publisher" and result["rule"]["enabled"]:
            try:
                task = await self.plugin.update_source(result["rule"]["id"], True)
                result = {**result, "task_id": self._remember_task(task)}
            except (ValueError, RuntimeError) as failure:
                code_str, _, detail = str(failure).partition(": ")
                result = {**result, "task_error": {"code": code_str, "detail": detail or code_str}}
        return result

    async def _dispatch(self, method, path, data):
        plugin, parts = self.plugin, path.split("/")[2:]
        if parts == ["games"] and method == "GET":
            return await self._list_games()
        if parts == ["games", "installations", "current"] and method == "GET":
            return {"installation": self._installation}
        if parts == ["sources"]:
            if method == "GET":
                snap = await plugin.list_sources()
                return {"sources": snap["sources"], "settings_revision": snap["settings_revision"]}
            if method == "POST" and set(data) == {"code"}:
                return await self._import(data["code"])
        if parts == ["script-prompt"] and method == "GET":
            return await plugin.get_script_source_prompt()
        if parts == ["updates"] and method == "POST" and set(data) <= {"force"}:
            force = data.get("force", False)
            if type(force) is not bool:
                raise ValueError("invalid_request")
            await plugin.list_sources()
            active = [t["key"] for t in await plugin.source_task_status() if t["kind"] == "update_source" and t["state"] not in TERMINAL]
            targets = await plugin.bridge.call_sync("source_update_targets", {"active_source_ids": active})
            tasks = [{"source_id": sid, "task_id": self._remember_task(await plugin.update_source(sid, force))} for sid in targets["source_ids"]]
            return {"task_ids": [t["task_id"] for t in tasks], "tasks": tasks}
        if len(parts) == 2 and parts[0] == "sources" and method == "DELETE":
            return await plugin.remove_source(parts[1], refresh=False)
        if len(parts) == 3 and parts[0] == "sources":
            sid, op = parts[1:]
            if op == "script" and method == "GET":
                return await plugin.get_script_source(sid)
            if op == "script" and method == "PUT" and set(data) == {"code"}:
                return await self._import(data["code"], sid)
            if method == "PUT":
                if op == "enabled" and set(data) == {"enabled"}:
                    return await plugin.set_source_enabled(sid, data["enabled"], refresh=False)
                if op == "name" and set(data) == {"name"}:
                    if not isinstance(data["name"], str):
                        raise ValueError("invalid_request")
                    return await plugin.set_source_name(sid, data["name"], refresh=False)
                if op == "interval" and set(data) == {"interval_hours"}:
                    return await plugin.set_source_update_interval(sid, data["interval_hours"])
            if op == "updates" and method == "POST" and set(data) <= {"force"}:
                return {"task_id": self._remember_task(await plugin.update_source(sid, data.get("force", False)))}
        if len(parts) in (2, 3) and parts[0] == "tasks":
            tid, is_install = parts[1], parts[1] in self._install_tasks
            if not is_install and tid not in self._tasks:
                raise ValueError("task_not_found")
            if len(parts) == 2 and method == "GET":
                action = plugin.task_status if is_install else plugin.source_task_status
            elif len(parts) == 3 and parts[2] == "cancel" and method == "POST" and not data:
                action = plugin.cancel_task if is_install else plugin.cancel_source_task
            else:
                raise ValueError("not_found")
            return self._task_snapshot(await action(tid), is_install)
        raise ValueError("not_found")
