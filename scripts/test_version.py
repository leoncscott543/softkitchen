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
        for path in ("halo/cli.rs", "halo/RELEASE.md", "scripts/halo.cmd", "scripts/package.py",
                     "scripts/targets.json", "Cargo.lock", "halo.sh", "scripts/cosmopolitan-icon.patch"):
            with self.assertRaises(ValueError, msg=path):
                version.plan(same, same, {path})
        self.assertEqual(version.plan(same, (0, 2, 0), {"Cargo.toml"}), (True, True))
        with self.assertRaises(ValueError):
            version.plan(same, (0, 0, 99), {"Cargo.toml"})

    def test_integration_checks_run_on_their_hosts_without_releasing(self):
        same = (0, 1, 2)
        for path in (".github/workflows/halo.yml", ".github/scripts/android.sh", "scripts/version.py", "scripts/release.py",
                     "scripts/test-msvc.cmd", "scripts/handoff.py", "tests/core_cli.rs",
                     "scripts/halo_session.py", "scripts/missing_input.py", "hotskillet/explain.py",
                     "halo/test_cli.py", "halo/fixtures/dinner/main.c", "halo/fixtures/embedded.rs"):
            with self.subTest(path=path):
                self.assertEqual(version.plan(same, same, {path}), (True, False))
        # A fixture cannot mask a simultaneous edit to the actual product.
        mixed = {"halo/fixtures/embedded.rs", "halo/cli.rs"}
        with self.assertRaisesRegex(ValueError, "Product changed"):
            version.plan(same, same, mixed)
        self.assertEqual(version.plan(same, (0, 1, 3), mixed), (True, True))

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
            lab = Path("halo/lab/Cargo.lock")
            lab.parent.mkdir()
            lab_data = (b'[[package]]\nname = "lab"\nversion = "0.1.9"\n'
                        b'[[package]]\n' + pkg.replace(b"\r\n", b"\n"))
            lab.write_bytes(lab_data)
            Path("scripts").mkdir()
            Path("scripts/release.py").touch()
            git("add", "Cargo.toml", "Cargo.lock", "halo", "scripts")
            git("commit", "-qm", "Before")
            base = version.git("rev-parse", "HEAD").strip()
            git("mv", "halo/cli.rs", "retired.txt")
            git("commit", "-qm", "Remove a product input")
            args = [sys.executable, str(script), "prepare", "--base", base]
            lab.write_bytes(lab_data + b"# unfinished\n")
            self.assertNotEqual(subprocess.run(args, capture_output=True).returncode, 0)
            self.assertTrue(manifest.read_bytes().endswith(pkg))
            self.assertTrue(lab.read_bytes().endswith(b"# unfinished\n"))
            lab.write_bytes(lab_data)
            subprocess.run(args, check=True, capture_output=True)
            self.assertIn(b'version = "0.1.10"\r\n', manifest.read_bytes())
            self.assertTrue(lock.read_bytes().endswith(dep))
            self.assertEqual(lab.read_bytes(), lab_data.replace(
                b'"softkitchen-halo"\nversion = "0.1.9"', b'"softkitchen-halo"\nversion = "0.1.10"'))
            git("commit", "-qam", "Version")
            subprocess.run(args, check=True, capture_output=True)
            self.assertFalse(version.git("status", "--porcelain"))
            result = subprocess.check_output([sys.executable, str(script), "plan", "--base", base],
                                             text=True)
            self.assertEqual(result.splitlines(), ["full=true", "publish=true", "tag=v0.1.10"])
            lab.write_bytes(lab_data)
            with self.assertRaisesRegex(ValueError, "halo/lab/Cargo.lock"):
                version.checked_files()

    def test_mismatched_lock_keeps_manifest_intact(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            version.git("init", "-q")
            old = '[package]\nname = "halo"\nversion = "0.1.0"\n'
            Path("Cargo.toml").write_text(old)
            Path("Cargo.lock").write_text("version = 4")
            with self.assertRaises(ValueError):
                version.prepare((0, 1, 0), {"halo.sh"})
            self.assertEqual(Path("Cargo.toml").read_text(), old)

    def test_tracked_lab_must_match_and_a_private_lab_stays_untouched(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp):
            version.git("init", "-q")
            package = b'name = "halo"\nversion = "0.1.0"\n'
            manifest, lock, lab = map(Path, ("Cargo.toml", "Cargo.lock", "halo/lab/Cargo.lock"))
            manifest.write_bytes(b"[package]\n" + package)
            lock.write_bytes(b"[[package]]\n" + package)
            lab.parent.mkdir(parents=True)
            lab.write_bytes(b"[[package]]\n" + package.replace(b"0.1.0", b"0.0.9"))
            original = {p: p.read_bytes() for p in (manifest, lock, lab)}
            version.git("add", "--", lab.as_posix())
            with self.assertRaisesRegex(ValueError, "halo/lab/Cargo.lock"):
                version.prepare((0, 1, 0), {"halo.sh"})
            self.assertEqual(original, {p: p.read_bytes() for p in original})
            version.git("rm", "--cached", "--", lab.as_posix())
            self.assertEqual(version.prepare((0, 1, 0), {"halo.sh"}), ["Cargo.toml", "Cargo.lock"])
            self.assertEqual(lab.read_bytes(), original[lab])


if __name__ == "__main__":
    unittest.main()
