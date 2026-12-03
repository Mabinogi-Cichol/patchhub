"""Session-scoped LAN source management and patch installation."""
import asyncio
import errno
import hmac
import ipaddress
import json
import logging
import os
import uuid
from pathlib import Path
import secrets
import socket
import struct

from bridge import CoreError
from source_service import TERMINAL
from state_host import clean_orphan_uploads

PREFERRED_PORT = 47625
ASSETS = {"/": "index.html", "/index.html": "index.html", "/app.js": "app.js", "/style.css": "style.css"}
CSP = ("default-src 'self'; style-src 'self'; script-src 'self'; connect-src 'self'; "
       "img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'")


def local_ipv4_addresses():
    import fcntl
    addresses = {}
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as channel:
        for _, name in socket.if_nameindex():
            try:
                value = fcntl.ioctl(channel.fileno(), 0x8915,
                                    struct.pack("256s", name.encode()))
            except OSError:
                # Interfaces without IPv4 do not have a SIOCGIFADDR result.
                continue
            address = ipaddress.IPv4Address(value[20:24])
            if not address.is_loopback and not address.is_unspecified:
                physical = (Path("/sys/class/net") / name / "device").exists()
                addresses[str(address)] = physical or addresses.get(str(address), False)
    return sorted(addresses, key=lambda address: (not addresses[address], address))


class RemoteServer:
    def __init__(self, plugin, assets):
        self.plugin = plugin
        self.assets = Path(assets)
        self._runner = None
        self._url = None
        self._key = None
        self._last_pin = None
        self._lifecycle = asyncio.Lock()
        self._tasks = set()
        self._install_tasks = set()
        self._games = {}
        self._installation = None
        self._receiving = None
        self._stale_uploads_checked = False

    def status(self):
        return {"enabled": self._runner is not None, "addresses": local_ipv4_addresses(),
                "url": self._url, "access_key": self._key}

    def recover_uploads(self):
        try:
            self._stale_uploads_checked = clean_orphan_uploads(self.plugin.bridge.state_dir)
        except (OSError, ValueError):
            logging.getLogger(__name__).exception("remote_upload_recovery_failed")

    async def start(self, address):
        from aiohttp import web
        async with self._lifecycle:
            if self._runner is not None:
                return self.status()
            if not isinstance(address, str) or address not in local_ipv4_addresses():
                raise ValueError("invalid_remote_address")
            # Catch incomplete packaging before publishing a listening address.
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
            port = runner.addresses[0][1]
            self._url = f"http://{address}:{port}"
            pin = secrets.randbelow(1_000_000)
            while pin == self._last_pin:
                pin = secrets.randbelow(1_000_000)
            self._last_pin = pin
            self._key = f"{pin:06d}"
            self._runner = runner
            return self.status()

    def abort_receive(self):
        if self._receiving is not None:
            self._receiving.cancel()
        return self._receiving

    async def stop(self):
        async with self._lifecycle:
            runner = self._runner
            self._runner = self._url = self._key = None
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
        def error(status, code, detail=None):
            return web.json_response({"code": code, "detail": detail or code}, status=status)

        if self._url is None or request.headers.get("Host") != self._url.removeprefix("http://"):
            return error(403, "invalid_host")
        headers = {"Cache-Control": "no-store", "X-Content-Type-Options": "nosniff",
                   "Content-Security-Policy": CSP}
        if not request.path.startswith("/api/"):
            name = ASSETS.get(request.path)
            if request.method not in ("GET", "HEAD") or name is None:
                return error(404, "not_found")
            asset = self.assets / name
            if name == "index.html":
                nonce = secrets.token_urlsafe(18)
                headers["Content-Security-Policy"] = CSP.replace("style-src 'self'", f"style-src 'self' 'nonce-{nonce}'")
                html = asset.read_text(encoding="utf-8").replace("__PATCHHUB_STYLE_NONCE__", nonce, 1)
                return web.Response(text=html, content_type="text/html", headers=headers)
            return web.FileResponse(asset, headers=headers)
        authorization = request.headers.get("Authorization", "")
        if not hmac.compare_digest(authorization.encode(), f"Bearer {self._key}".encode()):
            return error(401, "unauthorized")
        if request.method not in ("GET", "HEAD") and request.headers.get("Origin") != self._url:
            return error(403, "invalid_origin")
        try:
            parts = request.path.split("/")
            if request.method == "POST" and len(parts) == 5 and parts[2] == "games" and parts[4] == "installations":
                result = await self._upload(request, parts[3])
                return web.json_response(result, status=202, headers=headers)
            if request.method == "GET" and request.path == "/api/games/artwork":
                result = await self._game_artwork(request.query.getall("appids", []))
                return web.json_response(result, headers=headers)
            data = {}
            if request.method in ("POST", "PUT") and request.can_read_body:
                if request.content_type != "application/json":
                    return error(400, "invalid_request")
                data = await request.json()
                if not isinstance(data, dict):
                    return error(400, "invalid_request")
            result = await self._dispatch(request.method, request.path, data)
        except (json.JSONDecodeError, UnicodeError):
            return error(400, "invalid_request")
        except CoreError as failure:
            return error(400, failure.code, failure.detail)
        except (ValueError, RuntimeError) as failure:
            code, separator, detail = str(failure).partition(": ")
            status = 404 if code in ("not_found", "task_not_found", "game_not_found") else 409 if code in (
                "installer_busy", "app_closing", "plugin_update_in_progress", "source_task_running", "remote_closed") else 400
            return error(status, code, detail if separator else None)
        except OSError as failure:
            return error(507 if failure.errno == errno.ENOSPC else 500,
                         "upload_storage_full" if failure.errno == errno.ENOSPC else "storage_error", str(failure))
        return web.json_response(result, headers=headers)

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
        fmt = request.headers.get("X-Patch-Format")
        submission = request.headers.get("X-Submission-Id", "")
        try:
            valid_submission = str(uuid.UUID(submission, version=4)) == submission
        except ValueError:
            valid_submission = False
        if request.content_type != "application/octet-stream" or fmt not in ("exe", "zip") or not valid_submission:
            raise ValueError("invalid_request")
        if self._receiving is not None:
            raise RuntimeError("installer_busy")
        self._check_install_available()
        self._receiving = asyncio.current_task()
        session = self._key
        game, instance = self._games[game_id]
        record = {"submission_id": submission, "game": game, "format": fmt, "state": "receiving"}
        self._installation = record
        upload_id = str(uuid.uuid4())
        directory = self.plugin.bridge.state_dir / "host-v3/remote-uploads"
        partial = directory / (upload_id + ".partial")
        final = directory / (upload_id + "." + fmt)
        accepted = False
        try:
            from aiohttp import ClientPayloadError
            if not self._stale_uploads_checked:
                self._stale_uploads_checked = clean_orphan_uploads(self.plugin.bridge.state_dir)
            with partial.open("xb") as output:
                identity = self.plugin.bridge.process_identity
                if identity:
                    os.fchown(output.fileno(), identity["user"], identity["group"])
                received = 0
                try:
                    async for chunk in request.content.iter_chunked(256 * 1024):
                        output.write(chunk)
                        received += len(chunk)
                except (ClientPayloadError, ConnectionResetError) as failure:
                    raise ValueError("upload_incomplete") from failure
            if received == 0 or (request.content_length is not None and received != request.content_length):
                raise ValueError("upload_incomplete")
            if self._key != session or self._runner is None:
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
                logging.getLogger(__name__).exception("remote_upload_cleanup_failed")
            finally:
                self._receiving = None

    async def _list_games(self):
        session = self._key
        report = await self.plugin.bridge.scan()
        if self._key != session or self._runner is None:
            raise RuntimeError("remote_closed")
        rows = [row["game"] for row in report["installs"] if row["game"]["availability"] == "installed"]
        counts = {}
        for game in rows:
            counts[game["appid"]] = counts.get(game["appid"], 0) + 1
        existing = {instance: key for key, (_, instance) in self._games.items()}
        games = {}
        for game in rows:
            instance = game["instance_id"]
            game_id = existing.get(instance) or str(uuid.uuid4())
            item = {"game_id": game_id, "appid": game["appid"],
                    "name": (game.get("localized_name") or "").strip() or game["name"]}
            if counts[game["appid"]] > 1:
                item["library"] = game["library_path"]
            games[game_id] = (item, instance)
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
            appid = int(value)
            if appid not in allowed:
                raise ValueError("game_not_found")
            appids[appid] = None
        session = self._key
        result = await self.plugin.bridge.call_sync("steam_library_artwork", {"appids": list(appids)})
        if self._key != session or self._runner is None:
            raise RuntimeError("remote_closed")
        return result

    @staticmethod
    def _install_snapshot(task):
        return {"task_id": task["task_id"], "running": task["state"] not in TERMINAL,
                "cancel_requested": task["state"] in ("cancelling", "cancelled"),
                "progress": {key: task[key] for key in ("stage", "bytes_done", "total_bytes", "files_done", "total_files")},
                "result": task["result"],
                "error": {"code": task["error"], "detail": task.get("error_detail") or task["error"]} if task["error"] else None,
                "control_error": None}

    def _remember_task(self, task):
        # Retain only ids still owned by the existing bounded task registry.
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
                code, _, detail = str(failure).partition(": ")
                result = {**result, "task_error": {"code": code, "detail": detail or code}}
        return result

    @staticmethod
    def _task_snapshot(task):
        return {"task_id": task["task_id"], "running": task["state"] not in TERMINAL,
                "cancel_requested": task["state"] in ("cancelling", "cancelled"),
                "progress": task["progress"], "result": task["result"],
                "error": {"code": task["error"], "detail": task["error_detail"] or task["error"]}
                    if task["error"] else None, "control_error": None}

    async def _dispatch(self, method, path, data):
        plugin = self.plugin
        parts = path.split("/")[2:]
        if parts == ["games"] and method == "GET":
            return await self._list_games()
        if parts == ["games", "installations", "current"] and method == "GET":
            return {"installation": self._installation}
        if parts == ["sources"]:
            if method == "GET":
                snapshot = await plugin.list_sources()
                return {"sources": snapshot["sources"], "settings_revision": snapshot["settings_revision"]}
            if method == "POST" and set(data) == {"code"}:
                return await self._import(data["code"])
        if parts == ["script-prompt"] and method == "GET":
            return await plugin.get_script_source_prompt()
        if parts == ["updates"] and method == "POST" and set(data) <= {"force"}:
            force = data.get("force", False)
            if type(force) is not bool:
                raise ValueError("invalid_request")
            sources = (await plugin.list_sources())["sources"]
            active = {task["key"] for task in await plugin.source_task_status()
                      if task["kind"] == "update_source" and task["state"] not in TERMINAL}
            tasks = []
            for source in sources:
                if source["enabled"] and source["role"] == "publisher" and source["id"] not in active:
                    task_id = self._remember_task(await plugin.update_source(source["id"], force))
                    tasks.append({"source_id": source["id"], "task_id": task_id})
            return {"task_ids": [task["task_id"] for task in tasks], "tasks": tasks}
        if len(parts) == 2 and parts[0] == "sources" and method == "DELETE":
            return await plugin.remove_source(parts[1], refresh=False)
        if len(parts) == 3 and parts[0] == "sources":
            source_id, operation = parts[1:]
            if operation == "script":
                if method == "GET":
                    return await plugin.get_script_source(source_id)
                if method == "PUT" and set(data) == {"code"}:
                    return await self._import(data["code"], source_id)
            if method == "PUT":
                if operation == "enabled" and set(data) == {"enabled"}:
                    return await plugin.set_source_enabled(source_id, data["enabled"], refresh=False)
                if operation == "name" and set(data) == {"name"}:
                    if not isinstance(data["name"], str):
                        raise ValueError("invalid_request")
                    return await plugin.set_source_name(source_id, data["name"], refresh=False)
                if operation == "interval" and set(data) == {"interval_hours"}:
                    return await plugin.set_source_update_interval(source_id, data["interval_hours"], refresh=False)
            if operation == "updates" and method == "POST" and set(data) <= {"force"}:
                return {"task_id": self._remember_task(await plugin.update_source(source_id, data.get("force", False)))}
        if len(parts) in (2, 3) and parts[0] == "tasks":
            task_id = parts[1]
            if task_id in self._install_tasks:
                if len(parts) == 2 and method == "GET":
                    return self._install_snapshot(await plugin.task_status(task_id))
                if len(parts) == 3 and parts[2] == "cancel" and method == "POST" and not data:
                    return self._install_snapshot(await plugin.cancel_task(task_id))
            if task_id not in self._tasks:
                raise ValueError("task_not_found")
            if len(parts) == 2 and method == "GET":
                return self._task_snapshot(await plugin.source_task_status(task_id))
            if len(parts) == 3 and parts[2] == "cancel" and method == "POST" and not data:
                return self._task_snapshot(await plugin.cancel_source_task(task_id))
        raise ValueError("not_found")
