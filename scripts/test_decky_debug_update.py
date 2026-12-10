"""Debug harness failure boundaries; no network or real device writes."""
import importlib.util, json, shlex, subprocess, sys, tempfile, types, unittest, zipfile
from pathlib import Path
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('debug_update', Path(__file__).with_name('decky-debug-update.py'))
m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)

class DebugHarnessTests(unittest.TestCase):
    def test_upload_failure_cleans_only_its_staging_without_installing(self):
        with tempfile.TemporaryDirectory() as d:
            root, cmds = Path(d), []
            for name, ver in [('current', '0.5.3'), ('target', '0.5.4')]:
                with zipfile.ZipFile(root / f'{name}.zip', 'w') as zf: zf.writestr('patchhub/package.json', json.dumps({'version': ver}))
            def run(cmd, **_):
                cmds.append(cmd)
                if cmd[0] == 'scp' and '-r' not in cmd: raise subprocess.CalledProcessError(1, cmd)
                return subprocess.CompletedProcess(cmd, 0, stdout='/home/paired-user', stderr='')
            get = lambda url: {'key_path': 'paired-key'} if url.endswith('ssh_key_path') else {'name': 'selected-device', 'address': '192.0.2.1', 'login': 'paired-user'}
            argv = ['decky-debug-update.py', '--current-package', str(root / 'current.zip'), '--target-package', str(root / 'target.zip'), '--known-hosts', str(root / 'known_hosts')]
            with patch.object(m, 'ROOT', root), patch.object(m, 'get', get), patch.object(m.subprocess, 'run', run), \
                    patch.object(sys, 'argv', argv), patch.dict(sys.modules, {'app_update': types.SimpleNamespace(newer=lambda a, b: True)}):
                with self.assertRaises(subprocess.CalledProcessError): m.main()
            self.assertFalse(any(' bootstrap' in c[-1] or ' clean' in c[-1] for c in cmds))
            cleanup = shlex.split(next(c[-1] for c in cmds if c[-1].startswith('python3 -c ')))[2]
            self.assertIn("p.resolve().parent==Path.home()/'patchhub-validation'", cleanup)
            self.assertIn('/home/paired-user/patchhub-validation/debug-update-', cleanup)
            self.assertIn('StrictHostKeyChecking=yes', cmds[0])
            self.assertTrue(json.loads(next((root / '.artifacts').glob('*/cleanup.json')).read_text())['remote_staging_removed'])
