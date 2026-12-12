"""Exercise the host's real detached worker launch, without installing a plugin."""
import os, shutil, subprocess, sys, tempfile, time, unittest
from pathlib import Path

@unittest.skipIf(os.name == 'nt', 'Decky process sessions are POSIX')
class DetachedUpdateTests(unittest.TestCase):
    def test_worker_survives_host_termination_and_plugin_directory_removal(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp); plugin, worker_dir = root / 'plugin', root / 'worker'
            (plugin / 'backend').mkdir(parents=True)
            (plugin / 'package.json').write_text('{"version":"0.3.0"}')
            (plugin / 'backend/install-decky.py').write_text(
                "import json,sys,time\nfrom pathlib import Path\n"
                "r=Path(json.loads(Path(sys.argv[2]).read_text())['status']).parent\n"
                "(r/'started').write_text('ready')\n"
                "while not (r/'continue').exists(): time.sleep(.01)\n"
                "(r/'survived').write_text('yes')\n")
            parent = root / 'parent.py'
            parent.write_text(
                f"import sys,time\nfrom pathlib import Path\nsys.path.insert(0,{str(Path(__file__).parent.resolve())!r})\n"
                f"from app_update import AppUpdate\ns=AppUpdate(Path({str(plugin)!r}),Path({str(root)!r}))\n"
                f"s.worker_dir=Path({str(worker_dir)!r});s.result={{'state':'available','tag':'v0.4.0'}};s.start('v0.4.0')\n"
                "while True: time.sleep(1)\n")
            host = subprocess.Popen([sys.executable, str(parent)])
            try:
                deadline = time.monotonic() + 10
                while not (worker_dir / 'started').exists():
                    if host.poll() is not None or time.monotonic() >= deadline: self.fail('detached worker did not start')
                    time.sleep(.01)
                host.terminate(); host.wait(timeout=10); shutil.rmtree(plugin)
                (worker_dir / 'continue').write_text('continue')
                while not (worker_dir / 'survived').exists():
                    if time.monotonic() >= deadline: self.fail('worker did not survive parent termination')
                    time.sleep(.01)
                self.assertEqual((worker_dir / 'survived').read_text(), 'yes')
            finally:
                if host.poll() is None: host.terminate(); host.wait(timeout=10)
