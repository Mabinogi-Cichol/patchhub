"""Run the exact README one-liner with a fake download, never a real install."""
import json, os, re, shlex, subprocess, sys, tempfile, unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
URL = "https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/scripts/install-decky.py"
ENTRY_URL = "https://raw.githubusercontent.com/Mabinogi-Cichol/patchhub/main/install.sh"


def read_command(path):
    cmds = re.findall(r"```bash[ \t]*\n[ \t]*(curl [^\n]+?)[ \t]*\n[ \t]*```", path.read_text(encoding="utf-8"))
    return next(c for c in cmds if c == f"curl -fsSL {ENTRY_URL} | bash")


class DocumentationTests(unittest.TestCase):
    def test_root_and_client_readme_share_one_complete_command(self):
        cmd = read_command(ROOT / "README.md")
        self.assertEqual(cmd, read_command(ROOT / "apps/decky/README.md"))
        self.assertEqual(shlex.split(cmd), ["curl", "-fsSL", ENTRY_URL, "|", "bash"])


@unittest.skipUnless(sys.platform == "linux", "README bootstrap targets SteamOS Bash")
class BootstrapTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(); self.root = Path(self.tmp.name)
        self.bin, self.work = self.root / "bin", self.root / "run"; self.bin.mkdir(); self.work.mkdir()
        self.payload, self.entry, self.curl_args = self.root / "download.py", self.root / "entry.sh", self.root / "curl-args.txt"
        self.entry.write_text((ROOT / "install.sh").read_text(encoding="utf-8"), encoding="utf-8")
        curl = self.bin / "curl"
        curl.write_text('#!/bin/sh\nfor target; do :; done\nprintf "%s\\n" "$target" >> "$BOOTSTRAP_CURL_ARGS"\n'
                        'case "$target" in "$BOOTSTRAP_ENTRY_URL") cat -- "$BOOTSTRAP_ENTRY_SCRIPT"; exit 0;; '
                        '"$BOOTSTRAP_SOURCE_URL") cat -- "$BOOTSTRAP_PAYLOAD"; exit "$BOOTSTRAP_CURL_STATUS";; *) exit 90;; esac\n', encoding="utf-8")
        curl.chmod(0o755); (self.bin / "python3").symlink_to(sys.executable)
        self.env = {**os.environ, "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
                    "BOOTSTRAP_PAYLOAD": str(self.payload), "BOOTSTRAP_CURL_ARGS": str(self.curl_args),
                    "BOOTSTRAP_CURL_STATUS": "0", "BOOTSTRAP_ENTRY_SCRIPT": str(self.entry),
                    "BOOTSTRAP_SOURCE_URL": URL, "BOOTSTRAP_ENTRY_URL": ENTRY_URL}
    def tearDown(self): self.tmp.cleanup()

    def run_cmd(self, src, args=()):
        self.payload.write_text(src, encoding="utf-8")
        cmd = read_command(ROOT / "README.md") + (" -s -- " + shlex.join(args) if args else "")
        return subprocess.run(["bash", "-c", cmd], cwd=self.work, env=self.env, capture_output=True, text=True, timeout=10)

    def test_bootstrap_forwarding_errors_tty_and_truncation(self):
        args = ["--version", "v0.1.0", "--homebrew", "/tmp/has spaces"]
        r = self.run_cmd("import json,sys; print(json.dumps(sys.argv[1:]))", args)
        self.assertEqual((r.returncode, json.loads(r.stdout), self.curl_args.read_text().splitlines(), list(self.work.iterdir())), (0, args, [ENTRY_URL, URL], []))
        r_help = self.run_cmd((ROOT / "scripts/install-decky.py").read_text(encoding="utf-8"), ["--help"])
        self.assertEqual(r_help.returncode, 0); self.assertIn("--recover", r_help.stdout)
        self.assertEqual(self.run_cmd("raise SystemExit(7)").returncode, 7)
        self.assertNotEqual(self.run_cmd("").returncode, 0)
        marker = self.work / "bad"; self.env["BOOTSTRAP_CURL_STATUS"] = "22"
        self.assertEqual(self.run_cmd(f"from pathlib import Path; Path({str(marker)!r}).write_text('x')").returncode, 22)
        self.assertFalse(marker.exists()); self.env["BOOTSTRAP_CURL_STATUS"] = "0"
        import fcntl, termios
        self.payload.write_text("with open('/dev/tty') as t: print(t.readline().strip())", encoding="utf-8")
        master, slave = os.openpty()
        try:
            proc = subprocess.Popen(["bash", "-c", read_command(ROOT / "README.md")], cwd=self.work, env=self.env,
                                    stdin=slave, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                    preexec_fn=lambda: (os.setsid(), fcntl.ioctl(0, termios.TIOCSCTTY, 0)))
            os.write(master, b"confirm\n"); out, err = proc.communicate(timeout=10)
            self.assertEqual((proc.returncode, out), (0, "confirm\n"), err)
        finally: os.close(master); os.close(slave)
        self.entry.write_text((ROOT / "install.sh").read_text(encoding="utf-8").rsplit('patchhub_install "$@"', 1)[0], encoding="utf-8")
        self.curl_args.unlink()
        self.assertEqual(self.run_cmd(f"from pathlib import Path; Path({str(marker)!r}).write_text('x')").returncode, 0)
        self.assertEqual((self.curl_args.read_text().splitlines(), marker.exists()), ([ENTRY_URL], False))
