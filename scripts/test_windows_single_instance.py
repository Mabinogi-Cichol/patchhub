"""Compile the production Windows startup gate and exercise real processes/windows."""
import ctypes, os, shutil, subprocess, tempfile, time, unittest, uuid
from ctypes import wintypes
from pathlib import Path

RUNNER = Path(__file__).resolve().parents[1] / 'apps/windows-flutter/windows/runner'


@unittest.skipUnless(os.name == 'nt', 'Single-instance gate uses Win32')
class WindowsSingleInstanceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.build = tempfile.TemporaryDirectory(prefix='patchhub-single-instance-')
        cls.root = Path(cls.build.name); cls.executable = cls.root / 'instance.exe'; src = cls.root / 'instance.cpp'
        src.write_text(r'''#include "single_instance.h"
#include <iostream>
#include <string>
LRESULT CALLBACK WindowProc(HWND w, UINT m, WPARAM wp, LPARAM lp){if(m==WM_DESTROY){PostQuitMessage(0);return 0;}return DefWindowProcW(w,m,wp,lp);}
int wmain(int argc, wchar_t** argv){
 if(argc<2)return 2; SingleInstance inst(argv[1]); if(inst.error())return 3;
 if(!inst.is_primary()){inst.ActivateExistingWindow();std::cout<<"secondary"<<std::endl;return 0;}
 if(argc>2&&std::wstring(argv[2])==L"--defer-window"){std::cout<<"locked"<<std::endl;std::cin.get();}
 WNDCLASSW wc{}; wc.lpfnWndProc=WindowProc; wc.hInstance=GetModuleHandleW(nullptr); wc.lpszClassName=L"PatchHubSingleInstanceTest";
 if(!RegisterClassW(&wc))return 4;
 HWND w=CreateWindowW(wc.lpszClassName,L"PatchHub test",WS_OVERLAPPEDWINDOW,0,0,400,240,nullptr,nullptr,wc.hInstance,nullptr);
 if(!w||!inst.RegisterWindow(w))return 5; ShowWindow(w,SW_SHOWNOACTIVATE);
 std::cout<<"primary "<<reinterpret_cast<uintptr_t>(w)<<std::endl;
 MSG msg; while(GetMessageW(&msg,nullptr,0,0)>0){TranslateMessage(&msg);DispatchMessageW(&msg);} return 0;}''', encoding='utf-8')
        vswhere = Path(os.environ['ProgramFiles(x86)']) / 'Microsoft Visual Studio/Installer/vswhere.exe'
        inst = subprocess.check_output([str(vswhere), '-latest', '-products', '*', '-requires', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '-property', 'installationPath'], text=True).strip()
        cmd = subprocess.list2cmdline(['cl.exe', '/nologo', '/std:c++17', '/EHsc', '/W4', '/WX', '/wd4100', '/DUNICODE', '/D_UNICODE', '/utf-8',
                                       f'/I{RUNNER}', str(src), str(RUNNER / 'single_instance.cpp'), f'/Fe:{cls.executable}', '/link', 'user32.lib'])
        bs = cls.root / 'build.cmd'
        bs.write_text(f'@echo off\ncall "{Path(inst) / "VC/Auxiliary/Build/vcvars64.bat"}" >nul\nif errorlevel 1 exit /b %errorlevel%\n{cmd}\nexit /b %errorlevel%\n', encoding='utf-8')
        r = subprocess.run(['cmd.exe', '/d', '/c', str(bs)], cwd=cls.root, capture_output=True, text=True)
        if r.returncode: cls.build.cleanup(); raise RuntimeError(r.stdout + r.stderr)
        cls.user32 = ctypes.WinDLL('user32', use_last_error=True)
        cls.user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
        cls.user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]; cls.user32.IsIconic.argtypes = [wintypes.HWND]
        cls.kernel32 = ctypes.WinDLL('kernel32', use_last_error=True)
        cls.kernel32.OpenMutexW.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.LPCWSTR]; cls.kernel32.OpenMutexW.restype = wintypes.HANDLE
        cls.kernel32.CloseHandle.argtypes = [wintypes.HANDLE]

    @classmethod
    def tearDownClass(cls): cls.build.cleanup()
    def setUp(self): self.name, self.processes, self.windows = 'Local\\PatchHub.SingleInstance.Test.' + uuid.uuid4().hex, [], {}
    def tearDown(self):
        for p in self.processes:
            if p.poll() is None:
                if w := self.windows.get(p.pid): self.user32.PostMessageW(w, 0x0010, 0, 0)
                else: p.terminate()
                p.wait(10)
            p.stdin.close(); p.stdout.close(); p.stderr.close()

    def start(self, *args, executable=None):
        p = subprocess.Popen([str(executable or self.executable), self.name, *args], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.processes.append(p); return p

    def receipt(self, p):
        line = p.stdout.readline().strip()
        if line.startswith('primary '): self.windows[p.pid] = int(line.split()[1]); return 'primary'
        self.assertIn(line, ['secondary', 'locked'], p.stderr.read() if not line else line); return line

    def test_duplicate_restore_race_defer_other_install_probe_and_crash(self):
        p1 = self.start(); self.assertEqual(self.receipt(p1), 'primary'); w = self.windows[p1.pid]
        self.user32.ShowWindow(w, 6); self.assertTrue(self.user32.IsIconic(w))
        dup = self.start(); self.assertEqual((self.receipt(dup), dup.wait(10)), ('secondary', 0))
        dl = time.monotonic() + 5
        while self.user32.IsIconic(w) and time.monotonic() < dl: time.sleep(0.01)
        self.assertFalse(self.user32.IsIconic(w))
        other = self.root / 'other'; other.mkdir(exist_ok=True); shutil.copyfile(self.executable, other / 'instance.exe')
        dup2 = self.start(executable=other / 'instance.exe'); self.assertEqual((self.receipt(dup2), dup2.wait(10)), ('secondary', 0))
        self.user32.PostMessageW(w, 0x0010, 0, 0); self.assertEqual(p1.wait(10), 0)
        up = self.start('--update-probe'); self.assertEqual(self.receipt(up), 'primary')
        up2 = self.start('--update-probe'); self.assertEqual((self.receipt(up2), up2.wait(10)), ('secondary', 0))
        h = self.kernel32.OpenMutexW(0x00100001, False, self.name); self.assertTrue(h)
        try:
            up.kill(); up.wait(10)
            rep = self.start(); self.assertEqual(self.receipt(rep), 'primary')
            self.user32.PostMessageW(self.windows[rep.pid], 0x0010, 0, 0); rep.wait(10)
        finally: self.kernel32.CloseHandle(h)
        procs = [self.start() for _ in range(8)]
        roles = [self.receipt(p) for p in procs]; self.assertEqual(roles.count('primary'), 1)
        for p, r in zip(procs, roles):
            if r == 'secondary': self.assertEqual(p.wait(10), 0)
            else: self.user32.PostMessageW(self.windows[p.pid], 0x0010, 0, 0); p.wait(10)
        df = self.start('--defer-window'); self.assertEqual(self.receipt(df), 'locked')
        d3 = self.start(); self.assertEqual((self.receipt(d3), d3.wait(10)), ('secondary', 0))
        df.stdin.write('\n'); df.stdin.flush(); self.assertEqual(self.receipt(df), 'primary')
