"""Decky application update state and installer handoff."""
import asyncio
import json
import re
import time
import os
import shutil
import subprocess
import signal
import urllib.parse
from pathlib import Path

from plugin_settings import _write_json

INTERVAL = 24 * 60 * 60


def debug_source(root):
    # Only explicit developer packages carry this marker; production packaging
    # excludes it. Never accept a source supplied by a candidate or RPC.
    path = Path(root) / 'debug-update-source.json'
    if not path.exists():
        return None
    base = json.loads(path.read_text(encoding='utf-8'))['base_url']
    url = urllib.parse.urlsplit(base)
    if (url.scheme != 'http' or url.hostname != '127.0.0.1' or not url.port
            or url.username or url.password or url.query or url.fragment
            or not re.fullmatch(r'/[a-zA-Z0-9-]+', url.path)):
        raise ValueError('debug 更新源必须是设备 loopback 的独立会话 HTTP 地址')
    return base


class AppUpdate:
    def __init__(self, root, state_dir, query=None, clock=time.time):
        self.root = Path(root)
        self.source = debug_source(self.root)
        self.path = Path(state_dir) / 'host-v3' / ('app-update-debug.json' if self.source else 'app-update.json')
        self.current = json.loads((self.root / 'package.json').read_text(encoding='utf-8'))['version']
        self.query = query or self._query
        self.clock = clock
        self.data = {}
        load_error = None
        try:
            if self.path.exists():
                self.data = json.loads(self.path.read_text(encoding='utf-8'))
        except (OSError, ValueError) as error:
            load_error = f'更新记录读取失败：{error}'
        self.result = self.data.get('candidate', {'state': 'idle', 'current': self.current})
        if self.result.get('current') != self.current:
            self.data.pop('last_attempt_at', None)
            self.result = {'state': 'idle', 'current': self.current}
        if load_error:
            self.result = {'state': 'failed', 'current': self.current, 'error': load_error}
        self.pending = None
        self.worker_dir = Path.home() / '.cache' / ('patchhub-app-update-debug' if self.source else 'patchhub-app-update')

    def _query(self):
        command = [str(self.root / 'bin/patchhub-core'), 'check_app_update', 'steamos', self.current]
        if self.source:
            command.append(self.source)
        process = subprocess.run(command, capture_output=True, encoding='utf-8')
        if process.returncode:
            raise RuntimeError(f'更新检查失败：{process.stderr.strip()}')
        return json.loads(process.stdout)

    def snapshot(self):
        worker = self.worker_dir / 'result.json'
        execution = json.loads(worker.read_text(encoding='utf-8')) if worker.exists() else None
        identity_file = self.worker_dir / 'worker.json'
        if execution and execution.get('state') in ('preparing', 'applying') and identity_file.exists():
            identity = json.loads(identity_file.read_text(encoding='utf-8'))
            process = Path('/proc') / str(identity['pid']) / 'cmdline'
            command = process.read_bytes().split(b'\0') if process.exists() else []
            if os.fsencode(str(self.worker_dir / 'install-decky.py')) not in command:
                # The worker can publish its terminal result while this snapshot
                # was checking /proc. Never replace a completed/failed result.
                latest = json.loads(worker.read_text(encoding='utf-8'))
                if latest.get('state') in ('completed', 'failed'):
                    execution = latest
                elif execution.get('stage') == 'restarting':
                    execution = {**execution, 'state': 'completed', 'restart': 'failed',
                        'restart_error': '重启执行进程已退出，客户端重启结果未确认'}
                    _write_json(worker, execution)
                else:
                    execution = {'state': 'failed', 'error': '更新进程已退出，请重试或恢复未完成的更新'}
                    _write_json(worker, execution)
        return {**self.result, 'execution': execution, 'skipped': bool(self.result.get('tag')) and self.data.get('skipped_tag') == self.result.get('tag'),
                'retry_at': self.data.get('retry_at'),
                'needs_recovery': (Path.home() / '.cache/patchhub-decky-install/journal.json').exists()}

    def start(self, tag=None, recover=False, restart_only=False, client_context=None):
        if not recover and not restart_only and (self.result.get('state') != 'available' or tag != self.result.get('tag')):
            raise ValueError('更新候选已变化，请重新检查')
        self.worker_dir.mkdir(mode=0o700, parents=True, exist_ok=True)
        status = self.snapshot().get('execution') or {}
        if restart_only and (status.get('state') != 'completed' or status.get('restart') != 'failed'):
            raise RuntimeError('没有需要重试的客户端重启')
        if status.get('state') in ('preparing', 'applying'):
            raise RuntimeError('更新已在进行，请查看更新结果或完成恢复')
        # This trusted script is copied outside the directory Loader will remove.
        python = shutil.which('python3')
        if not python:
            raise RuntimeError('未找到 SteamOS Python 3，请使用终端安装入口检查运行环境')
        shutil.copyfile(self.root / 'backend' / 'install-decky.py', self.worker_dir / 'install-decky.py')
        request = self.worker_dir / 'request.json'
        _write_json(request, {'candidate': {'tag': status['version']} if restart_only else self.result,
            'plugin': str(self.root), 'status': str(self.worker_dir / 'result.json'), 'recover': recover,
            'restart_only': restart_only, 'installed_version': status.get('version'), 'client_context': client_context})
        _write_json(self.worker_dir / 'result.json',
            {**status, 'state': 'applying', 'stage': 'restarting', 'percent': 100} if restart_only
            else {'state': 'applying', 'stage': 'recovering'} if recover else {'state': 'preparing', 'percent': 0})
        with (self.worker_dir / 'worker.log').open('wb') as log:
            environment = dict(os.environ)
            if 'LD_LIBRARY_PATH_ORIG' in environment:
                environment['LD_LIBRARY_PATH'] = environment.pop('LD_LIBRARY_PATH_ORIG')
            else:
                environment.pop('LD_LIBRARY_PATH', None)
            try:
                worker = subprocess.Popen([python, str(self.worker_dir / 'install-decky.py'), '--gui-request', str(request)],
                    stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True, close_fds=True, env=environment)
            except OSError:
                if restart_only:
                    _write_json(self.worker_dir / 'result.json', status)
                raise
        _write_json(self.worker_dir / 'worker.json', {'pid': worker.pid})
        return self.snapshot()

    def cancel(self):
        state = self.snapshot().get('execution') or {}
        if state.get('state') != 'preparing':
            raise RuntimeError('插件正在替换或恢复，请等待实际结果')
        identity = json.loads((self.worker_dir / 'worker.json').read_text(encoding='utf-8'))
        process = Path('/proc') / str(identity['pid'])
        command = (process / 'cmdline').read_bytes().split(b'\0')
        if os.fsencode(str(self.worker_dir / 'install-decky.py')) not in command:
            raise RuntimeError('更新进程身份已变化，请检查更新状态')
        os.kill(identity['pid'], signal.SIGTERM)
        return self.snapshot()

    async def check(self, manual=False):
        if self.pending:
            await self.pending
            return self.snapshot()
        now = self.clock()
        last = self.data.get('last_attempt_at', 0)
        if now < self.data.get('retry_at', 0) or (not manual and 0 <= now - last < INTERVAL):
            return self.snapshot()
        self.pending = asyncio.create_task(self._check(now))
        try:
            await self.pending
        finally:
            self.pending = None
        return self.snapshot()

    async def _check(self, now):
        self.data['last_attempt_at'] = now
        self.result = {'state': 'checking', 'current': self.current}
        try:
            self.result = await asyncio.to_thread(self.query)
            retry_at = self.result.pop('retry_at', None)
            if retry_at is not None:
                self.data['retry_at'] = retry_at
            if self.result['state'] != 'failed':
                self.data['last_success_at'] = now
                self.data.pop('retry_at', None)
        except Exception as error:
            self.result = {'state': 'failed', 'current': self.current, 'error': str(error)}
        self.data['candidate'] = self.result
        _write_json(self.path, self.data)

    def skip(self, tag):
        if tag != self.result.get('tag'):
            raise ValueError('更新候选已变化，请重新检查')
        self.data['skipped_tag'] = tag
        _write_json(self.path, self.data)
        return self.snapshot()

    def claim_notice(self):
        tag = self.result.get('tag')
        if self.result.get('state') != 'available' or tag in (self.data.get('skipped_tag'), self.data.get('last_notified_tag')):
            return None
        self.data['last_notified_tag'] = tag
        _write_json(self.path, self.data)
        return self.snapshot()

    async def close(self):
        if self.pending:
            await self.pending
