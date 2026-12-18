"""Exercise the packaged Bash launcher on Linux with simulated host identities."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
HOSTS = {
    # Each input represents what the shell on that host can observe.
    "x86_64-unknown-linux-gnu": ("Linux", "x86_64", "glibc 2.39"),
    "aarch64-unknown-linux-gnu": ("Linux", "aarch64", "glibc 2.40"),
    "x86_64-unknown-linux-musl": ("Linux", "x86_64"),
    "i686-unknown-linux-musl": ("Linux", "i686"),
    "aarch64-unknown-linux-musl": ("Linux", "aarch64"),
    "arm-unknown-linux-musleabihf": ("Linux", "armv6l"),
    "armv7-unknown-linux-musleabihf": ("Linux", "armv7l"),
    "riscv64gc-unknown-linux-musl": ("Linux", "riscv64"),
    "x86_64-apple-darwin": ("Darwin", "x86_64"),
    "aarch64-apple-darwin": ("Darwin", "arm64"),
    "x86_64-pc-windows-msvc": ("MINGW64_NT-10.0", "x86_64"),
    "i686-pc-windows-msvc": ("MSYS_NT-10.0", "i686"),
    "aarch64-pc-windows-msvc": ("MINGW64_NT-10.0", "aarch64"),
    "aarch64-linux-android": ("Linux", "aarch64", "android"),
    "armv7-linux-androideabi": ("Linux", "armv7l", "android"),
    "i686-linux-android": ("Linux", "i686", "android"),
    "x86_64-linux-android": ("Linux", "x86_64", "android"),
}


def executable(path, body):
    path.write_text("#!/bin/sh\n" + body + "\n")
    path.chmod(0o755)


@unittest.skipUnless(os.name == "posix", "run in a Unix shell or WSL")
class LauncherTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="halo launcher ")
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.project = root / "working tree"
        self.project.mkdir()
        self.launcher = root / "halo-universal/halo"
        self.bin = self.launcher.parent / "bin"
        self.bin.mkdir(parents=True)
        shutil.copyfile(ROOT / "halo.sh", self.launcher)
        self.launcher.chmod(0o755)
        self.tools = root / "tools"
        self.tools.mkdir()
        executable(self.tools / "uname", """
case "$1" in
    -s|'') echo "$TEST_SYSTEM" ;;
    -m) echo "$TEST_MACHINE" ;;
    -o) if [ "$TEST_ABI" = android ]; then echo Android; else echo GNU/Linux; fi ;;
    *) exit 1 ;;
esac""")
        executable(self.tools / "getconf", """
case "$1" in
    GNU_LIBC_VERSION) case "$TEST_ABI" in glibc*) echo "$TEST_ABI" ;; *) exit 1 ;; esac ;;
    LONG_BIT) echo "$TEST_BITS" ;;
    *) exit 1 ;;
esac""")
        for target in HOSTS:
            executable(self.binary(target), f"echo {target}")

    def binary(self, target):
        suffix = ".exe" if "windows" in target else ""
        return self.bin / f"halo-{target}{suffix}"

    def launch(self, system, machine, abi="", *, bits=None, args=(), stdin="", entry=None):
        env = dict(PATH=f"{self.tools}:{os.environ['PATH']}",
                   TEST_SYSTEM=system, TEST_MACHINE=machine, TEST_ABI=abi,
                   TEST_BITS=bits or ("64" if "64" in machine else "32"))
        if abi == "android":
            env["ANDROID_ROOT"] = "/system"
        return subprocess.run([entry or self.launcher, *args], input=stdin, text=True,
                              cwd=self.project, env=env, capture_output=True, timeout=5)

    def test_every_release_target(self):
        matrix = json.loads((ROOT / "scripts/targets.json").read_text())
        self.assertCountEqual(HOSTS, [row["target"] for rows in matrix.values() for row in rows])
        for target, host in HOSTS.items():
            with self.subTest(target=target):
                result = self.launch(*host)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, target + "\n")

    def test_32_bit_userland_on_a_64_bit_kernel(self):
        for machine, abi, target in [
            ("aarch64", "", "armv7-unknown-linux-musleabihf"),
            ("x86_64", "glibc 2.39", "i686-unknown-linux-musl"),
            ("aarch64", "android", "armv7-linux-androideabi"),
        ]:
            with self.subTest(machine=machine, abi=abi):
                result = self.launch("Linux", machine, abi, bits="32")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, target + "\n")

    def test_old_glibc_and_missing_gnu_build_use_static_linux(self):
        result = self.launch("Linux", "x86_64", "glibc 2.38")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "x86_64-unknown-linux-musl\n")
        self.binary("x86_64-unknown-linux-gnu").unlink()
        result = self.launch("Linux", "x86_64", "glibc 2.39")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "x86_64-unknown-linux-musl\n")

    def test_windows_arm64_can_use_a_native_gnu_build(self):
        self.binary("aarch64-pc-windows-msvc").unlink()
        executable(self.binary("aarch64-pc-windows-gnullvm"), "echo windows-arm64")
        result = self.launch("MINGW64_NT-10.0", "arm64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "windows-arm64\n")

    def test_symlink_preserves_caller_and_arguments(self):
        link = self.tools / "halo"
        link.symlink_to("../halo-universal/halo")
        executable(self.binary("aarch64-apple-darwin"),
                   r"""printf '%s\000' "$PWD" "$@"
cat
exit 17""")
        args = ["--once", "two words", "--", "*", "", "$HOME", "first\nsecond"]
        result = self.launch("Darwin", "arm64", entry="halo", args=args, stdin="hello\n")
        self.assertEqual(result.returncode, 17, result.stderr)
        self.assertEqual(result.stdout.split("\0"), [str(self.project), *args, "hello\n"])

    def test_unknown_and_unavailable_hosts_fail(self):
        self.binary("x86_64-apple-darwin").unlink()
        self.binary("aarch64-apple-darwin").chmod(0o644)
        for host in [("FreeBSD", "x86_64"), ("Linux", "mips"),
                     ("Darwin", "x86_64"), ("Darwin", "arm64")]:
            with self.subTest(host=host):
                result = self.launch(*host)
                self.assertNotEqual(result.returncode, 0)
                self.assertTrue(result.stderr.strip())


if __name__ == "__main__":
    unittest.main()
