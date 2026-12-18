"""Exercise version planning on committed changes, including renames and retries."""

import contextlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import version


class VersionTest(unittest.TestCase):
    def test_scope(self):
        same = (0, 1, 0)
        for path in ("AGENTS.md", "JOURNAL.md", "halo/README.md", "halo/lab/src/main.rs",
                     ".github/ISSUE_TEMPLATE/feature.yml", ".agents/skills/verify-halo/SKILL.md"):
            self.assertEqual(version.plan(same, same, {path}), (False, False))
        for path in ("scripts/release.py", ".github/workflows/halo.yml", "halo/test_cli.py"):
            self.assertEqual(version.plan(same, same, {path}), (True, False))
        for path in ("halo/cli.rs", "halo/RELEASE.md", "scripts/halo.cmd", "scripts/package.py",
                     "scripts/targets.json", "Cargo.lock", "halo.sh", "scripts/cosmopolitan-icon.patch"):
            with self.assertRaises(ValueError, msg=path):
                version.plan(same, same, {path})
        self.assertEqual(version.plan(same, (0, 2, 0), {"Cargo.toml"}), (True, True))
        with self.assertRaises(ValueError):
            version.plan(same, (0, 0, 99), {"Cargo.toml"})

    def test_only_plain_semver(self):
        for invalid in ("01.2.3", "1.2", "1.2.3-rc", "1.2.3/other", "1.2.３"):
            with self.assertRaises(ValueError):
                version.version(f'[package]\nversion = "{invalid}"')

    def test_patch_preserves_dependency_and_line_endings(self):
        script = Path(version.__file__).resolve()
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            def git(*args):
                version.git("-c", "user.name=Test", "-c", "user.email=test@example.org",
                            "-c", "commit.gpgSign=false", "-c", "core.autocrlf=false", *args)

            git("init", "-q")
            pkg = b'name = "softkitchen-halo"\r\nversion = "0.1.9"\r\n'
            manifest, lock = Path("Cargo.toml"), Path("Cargo.lock")
            manifest.write_bytes(b"[package]\r\n" + pkg)
            dep = b'[[package]]\r\nname = "dep"\r\nversion = "0.1.9"\r\n'
            lock.write_bytes(b"[[package]]\r\n" + pkg + dep)
            Path("halo").mkdir()
            Path("halo/cli.rs").write_text("fn main() {}")
            Path("scripts").mkdir()
            Path("scripts/release.py").touch()
            git("add", "Cargo.toml", "Cargo.lock", "halo", "scripts")
            git("commit", "-qm", "Before")
            base = version.git("rev-parse", "HEAD").strip()
            git("mv", "halo/cli.rs", "retired.txt")
            git("commit", "-qm", "Remove a product input")
            args = [sys.executable, str(script), "prepare", "--base", base]
            subprocess.run(args, check=True, capture_output=True)
            self.assertIn(b'version = "0.1.10"\r\n', manifest.read_bytes())
            self.assertTrue(lock.read_bytes().endswith(dep))
            git("commit", "-qam", "Version")
            subprocess.run(args, check=True, capture_output=True)
            self.assertFalse(version.git("status", "--porcelain"))
            result = subprocess.check_output([sys.executable, str(script), "plan", "--base", base],
                                             text=True)
            self.assertEqual(result.splitlines(), ["full=true", "publish=true", "tag=v0.1.10"])

    def test_mismatched_lock_keeps_manifest_intact(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            old = '[package]\nname = "halo"\nversion = "0.1.0"\n'
            Path("Cargo.toml").write_text(old)
            Path("Cargo.lock").write_text("version = 4")
            with self.assertRaises(ValueError):
                version.prepare((0, 1, 0), {"halo.sh"})
            self.assertEqual(Path("Cargo.toml").read_text(), old)


if __name__ == "__main__":
    unittest.main()
