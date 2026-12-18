"""Exercise the actual PowerShell updater in isolated program directories."""
import ctypes, hashlib, json, os, shutil, subprocess, tempfile, unittest, zipfile
from pathlib import Path
from update_manifest import prepare

SCRIPT = Path(__file__).with_name('windows-update.ps1')


@unittest.skipUnless(os.name == 'nt', 'Windows updater uses Windows PowerShell')
class WindowsUpdateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.build = tempfile.TemporaryDirectory()
        cls.executable = Path(cls.build.name) / 'probe.exe'
        src = Path(cls.build.name) / 'probe.cs'
        src.write_text('''using System;using System.IO;using System.Threading;using System.Collections.Generic;using System.Web.Script.Serialization;
class Probe{static int Main(string[] args){
 if(args.Length==2&&args[0]=="--hold"){while(!File.Exists(args[1]))Thread.Sleep(20);return 0;}
 var j=new JavaScriptSerializer();var req=j.Deserialize<Dictionary<string,object>>(File.ReadAllText(args[1]));var w=(string)req["work"];
 if(File.Exists(Path.Combine(AppDomain.CurrentDomain.BaseDirectory,"fail-probe")))return 7;
 File.WriteAllText(Path.Combine(w,"ready.json"),j.Serialize(new{pid=System.Diagnostics.Process.GetCurrentProcess().Id,version=(string)req["version"]}));
 while(!File.Exists(Path.Combine(w,"commit.json"))){if(File.Exists(Path.Combine(w,"abort.json")))return 1;Thread.Sleep(20);}
 File.WriteAllText(Path.Combine(w,"ack.json"),"{}");return 0;}}''', encoding='utf-8')
        subprocess.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command',
                        'Add-Type -Path $env:PROBE_SOURCE -ReferencedAssemblies System.Web.Extensions -OutputAssembly $env:PROBE_OUTPUT -OutputType ConsoleApplication'],
                       env={**os.environ, 'PROBE_SOURCE': str(src), 'PROBE_OUTPUT': str(cls.executable)}, check=True, capture_output=True)

    @classmethod
    def tearDownClass(cls): cls.build.cleanup()

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.root = Path(self.tmp.name)
        self.target, self.bundle, self.work = self.root / '程序 with spaces', self.root / 'bundle', self.root / 'transaction'
        for d in (self.target, self.bundle, self.work): d.mkdir()
        for r, ver in ((self.target, '0.3.0'), (self.bundle, '0.4.0')):
            shutil.copyfile(self.executable, r / 'patchhub.exe')
            (r / 'patchhub-core.exe').write_text(ver)
        (self.target / 'obsolete.dll').write_text('old'); (self.bundle / 'added.dll').write_text('new')
        prepare(self.target, '0.3.0'); (self.target / 'user.txt').write_text('preserve')

    def tearDown(self): self.tmp.cleanup()

    def run_ps(self, *extra, timeout=None):
        return subprocess.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', str(SCRIPT), *extra],
                              capture_output=True, text=True, timeout=timeout)

    def apply(self, corrupt=False, work=None, parent_id=0, timeout=None):
        self.work.mkdir(exist_ok=True)
        prepare(self.bundle, '0.4.0')
        arc = self.work / 'package.zip'
        with zipfile.ZipFile(arc, 'w', zipfile.ZIP_DEFLATED) as b:
            for f in self.bundle.iterdir(): b.write(f, f.name)
        sha = '0' * 64 if corrupt else hashlib.sha256(arc.read_bytes()).hexdigest()
        (self.work / 'request.json').write_text(json.dumps({'target': str(self.target), 'version': '0.4.0', 'sha256': sha}), encoding='utf-8')
        (self.work / 'apply.json').write_text('{}')
        return self.run_ps('-Target', str(self.target), '-Work', work or str(self.work), '-ParentId', str(parent_id), timeout=timeout)

    def short_path(self, path):
        buf = ctypes.create_unicode_buffer(32768)
        n = ctypes.windll.kernel32.GetShortPathNameW(str(path), buf, len(buf))
        if not n or buf.value == str(path): self.skipTest('No short path aliases')
        return buf.value

    def test_process_guards_and_parent_handoff(self):
        for exe in (self.target / 'patchhub.exe', Path(self.short_path(self.target)) / 'patchhub.exe'):
            caller = subprocess.Popen([str(self.target / 'patchhub.exe'), '--hold', str(self.root / 'sc')])
            other = subprocess.Popen([str(exe), '--hold', str(self.root / 'so')])
            try:
                res = self.apply(parent_id=caller.pid, timeout=15)
                self.assertNotEqual(res.returncode, 0)
                self.assertIn(f'PID {other.pid}', res.stderr)
                self.assertEqual((self.target / 'patchhub-core.exe').read_text(), '0.3.0')
            finally:
                (self.root / 'so').touch(); (self.root / 'sc').touch(); other.wait(10); caller.wait(10)
                (self.root / 'so').unlink(); (self.root / 'sc').unlink()
        other_dir = self.root / 'other'; other_dir.mkdir(); shutil.copyfile(self.executable, other_dir / 'patchhub.exe')
        ext = subprocess.Popen([str(other_dir / 'patchhub.exe'), '--hold', str(self.root / 'se')])
        cur = subprocess.Popen([str(self.target / 'patchhub.exe'), '--hold', str(self.work / 'prepared.json')])
        try:
            res = self.apply(parent_id=cur.pid)
            self.assertEqual((res.returncode, cur.wait(10), (self.target / 'patchhub-core.exe').read_text()), (0, 0, '0.4.0'))
            self.assertIsNone(ext.poll())
        finally:
            (self.root / 'se').touch(); ext.wait(10)
            if cur.poll() is None: cur.terminate(); cur.wait(10)

    def test_update_uninstall_and_short_work_path(self):
        res = self.apply(work=self.short_path(self.work))
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertEqual(((self.target / 'patchhub-core.exe').read_text(), (self.target / 'user.txt').read_text()), ('0.4.0', 'preserve'))
        self.assertFalse((self.target / 'obsolete.dll').exists() or self.work.exists())
        self.assertTrue((self.target / 'added.dll').exists())
        u = self.run_ps('-Mode', 'Uninstall', '-Target', str(self.target))
        self.assertEqual((u.returncode, [p.name for p in self.target.iterdir()]), (0, ['user.txt']))

    def test_update_allows_new_bundle_layout_changes(self):
        (self.bundle / 'patchhub-core.exe').unlink()
        res = self.apply()
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertFalse((self.target / 'patchhub-core.exe').exists())
        self.assertTrue((self.target / 'added.dll').exists())
        self.assertEqual((self.target / 'user.txt').read_text(), 'preserve')

    def test_failure_modes_and_interrupted_recovery(self):
        marker = self.target / '.patchhub-update.json'
        saved = {'target': str(self.target), 'work': str(self.root / 'other-work')}
        marker.write_text(json.dumps(saved), encoding='utf-8')
        self.assertIn('SHA-256 mismatch', self.apply(corrupt=True).stderr)
        self.assertEqual(json.loads(marker.read_text()), saved); marker.unlink()
        (self.target / 'added.dll').write_text('user')
        self.assertIn('unmanaged user file', self.apply().stderr)
        self.assertEqual((self.target / 'added.dll').read_text(), 'user'); (self.target / 'added.dll').unlink()
        (self.bundle / 'fail-probe').write_text('yes')
        self.assertIn('initialization failed', self.apply().stderr)
        self.assertEqual((self.target / 'patchhub-core.exe').read_text(), '0.3.0')
        self.assertTrue((self.target / 'obsolete.dll').exists())
        for use_short in (False, True):
            t_str = self.short_path(self.target) if use_short else str(self.target)
            w_str = self.short_path(self.work) if use_short else str(self.work)
            bdir = self.work / 'backup'; bdir.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(self.target / 'patchhub-core.exe', bdir / 'patchhub-core.exe')
            (self.target / 'patchhub-core.exe').write_text('partial'); (self.target / 'new-file.dll').write_text('partial')
            (self.work / 'journal.json').write_text(json.dumps({'target': t_str, 'phase': 'applying', 'registry': None,
                'entries': [{'path': 'patchhub-core.exe', 'existed': True}, {'path': 'new-file.dll', 'existed': False}]}), encoding='utf-8')
            marker.write_text(json.dumps({'target': t_str, 'work': w_str}), encoding='utf-8')
            r = self.run_ps('-Mode', 'Recover', '-Target', str(self.target))
            self.assertEqual((r.returncode, (self.target / 'patchhub-core.exe').read_text(), (self.target / 'new-file.dll').exists()), (0, '0.3.0', False))
            self.work.mkdir(exist_ok=True)
