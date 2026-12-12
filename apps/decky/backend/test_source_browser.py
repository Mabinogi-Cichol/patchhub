import asyncio, json, unittest
from threading import Event
from types import SimpleNamespace
from unittest.mock import AsyncMock, patch
from source_browser import SourceBrowserSession


class Socket:
    def __init__(self, packets): self.packets, self.sent = iter(packets), []
    async def __aenter__(self): return self
    async def __aexit__(self, *_): pass
    async def send_json(self, value): self.sent.append(value)
    async def __aiter__(self):
        for p in self.packets: yield SimpleNamespace(data=json.dumps(p))


class BrowserNavigationTest(unittest.IsolatedAsyncioTestCase):
    def session(self, packets):
        sock, s = Socket(packets), SourceBrowserSession(None)
        s.client = SimpleNamespace(ws_connect=lambda _: sock)
        s.target = {'webSocketDebuggerUrl': 'ws://localhost:8080/devtools/page/fixture'}
        return s, sock

    async def test_document_status_click_redirect_and_cancel(self):
        url = 'https://example.com/'
        s, _ = self.session([
            {'method': 'Network.responseReceived', 'params': {'type': 'Document', 'frameId': 'main', 'response': {'url': url, 'status': 403}}},
            {'method': 'Network.responseReceived', 'params': {'type': 'Document', 'frameId': 'child', 'response': {'url': url, 'status': 200}}},
            {'method': 'Page.loadEventFired'},
        ])
        with patch('source_browser._command', new=AsyncMock(return_value={'frameTree': {'frame': {'id': 'main'}}})), \
             patch('source_browser._evaluate', new=AsyncMock(return_value={'response_url': url, 'text': '<html/>'})):
            self.assertEqual((await s._get(url, ['example.com']))['status'], 403)
        req = {'url': url + 'patch/', 'method': 'CLICK', 'body': 'form button[type=submit]', 'page_hosts': ['example.com']}
        with patch('source_browser._evaluate', new=AsyncMock(return_value={'response_url': req['url'], 'status': 200, 'text': '<html/>'})) as ev:
            res = await s._request(req)
        self.assertEqual((res['method'], res['body']), ('CLICK', req['body']))
        self.assertIn('target.click()', ev.await_args.args[2])
        s2, sock = self.session([{'method': 'Fetch.requestPaused', 'params': {'requestId': 'r1', 'request': {'url': 'https://outside.example/'}}}])
        with patch('source_browser._command', new=AsyncMock(return_value={'frameTree': {'frame': {'id': 'main'}}})):
            with self.assertRaisesRegex(ValueError, 'source_browser_origin_changed'): await s2._get(url, ['example.com'])
        self.assertEqual(sock.sent[-1]['method'], 'Fetch.failRequest')
        cancel, entered, released = Event(), asyncio.Event(), asyncio.Event()
        s3 = SourceBrowserSession(cancel)
        async def slow(_):
            entered.set()
            try: await asyncio.Future()
            finally: released.set()
        with patch.object(s3, '_request', new=slow):
            t = asyncio.create_task(s3.request({}))
            await asyncio.wait_for(entered.wait(), 5); cancel.set()
            with self.assertRaisesRegex(ValueError, 'task_cancelled'): await t
        self.assertTrue(released.is_set())
