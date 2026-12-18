"""Exercise the release contract in temporary directories with dummy binaries."""

import hashlib
import io
import os
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

if __package__:
    from . import package
else:
    import package


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="halo release ")
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "halo.sh").write_bytes(b"#!/usr/bin/env bash\r\necho halo\r\n")
        (root / "scripts").mkdir()
        (root / "scripts/halo.cmd").write_bytes(b"@echo off\necho halo\n")
        (root / "scripts/halo.command").write_bytes(b"#!/bin/bash\r\necho halo\r\n")
        (root / "scripts/halo.desktop").write_bytes(b"[Desktop Entry]\r\nName=Halo\r\n")
        (root / "halo").mkdir()
        (root / "halo/RELEASE.md").write_bytes(b"# Halo\r\n")
        (root / "LICENSE-MIT").write_bytes(b"MIT terms\r\n")
        (root / "LICENSE-APACHE").write_bytes(b"Apache terms\n")
        location = patch.object(package, "ROOT", root)
        location.start()
        self.addCleanup(location.stop)
        self.binary = root / "test binary"
        self.binary.write_bytes(b"dummy")
        self.out = root / "artifacts"
        self.out.mkdir()
        self.manifest = self.out / "SHA256SUMS"

    def test_two_platforms_and_repeat_verification(self):
        win = package.pack("x86_64-pc-windows-msvc", self.binary, self.out)
        arm = package.pack("armv7-unknown-linux-musleabihf", self.binary, self.out)
        with zipfile.ZipFile(win) as archive:
            self.assertEqual(archive.namelist(), ["halo.exe", "README.md"])
            self.assertEqual(archive.read("halo.exe"), b"dummy")
            manual = archive.read("README.md")
            for item in (b"# Halo\n", b"MIT terms\n", b"Apache terms\n"):
                self.assertIn(item, manual)
        with tarfile.open(arm) as archive:
            self.assertEqual(archive.getnames(), ["halo", "README.md"])
            self.assertEqual(archive.extractfile("README.md").read(), manual)
            self.assertEqual(archive.getmember("halo").mode, 0o755)
        expected = "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in (arm, win))
        for _ in range(2):
            package.verify(self.out)
            self.assertEqual(self.manifest.read_bytes(), expected.encode("ascii"))
        self.manifest.write_bytes(b"old")
        with self.assertRaises(ValueError):
            package.verify(self.out)
        self.assertEqual(self.manifest.read_bytes(), b"old")

    def test_bad_members_do_not_create_a_manifest(self):
        good = ("halo", 0o755, b"dummy")
        manual = ("README.md", 0o644, package.readme())
        path = self.out / "halo-x86_64-unknown-linux-musl.tar.gz"
        for files in ([good], [good, good, manual], [("dir/halo", 0o755, b"x"), manual],
                      [("halo", 0o644, b"x"), manual], [("halo", 0o755, b""), manual],
                      [good, ("README.md", 0o644, b"wrong")]):
            with tarfile.open(path, "w:gz") as archive:
                for name, mode, data in files:
                    item = tarfile.TarInfo(name)
                    item.mode, item.size = mode, len(data)
                    archive.addfile(item, io.BytesIO(data))
            with self.assertRaises(ValueError):
                package.verify(self.out)
            self.assertFalse(self.manifest.exists())

    def test_empty_or_nested_release_is_rejected(self):
        with self.assertRaises(ValueError):
            package.verify(self.out)
        package.pack("aarch64-apple-darwin", self.binary, self.out)
        (self.out / "unexpected").mkdir()
        with self.assertRaises(ValueError):
            package.verify(self.out)
        self.assertFalse(self.manifest.exists())

    def test_complete_release_checks_names_even_if_count_matches(self):
        matrix = package.ROOT / "scripts/targets.json"
        matrix.write_text('{"native":[{"target":"aarch64-apple-darwin"}]}')
        package.pack("x86_64-apple-darwin", self.binary, self.out)
        with self.assertRaisesRegex(ValueError, "missing.*aarch64"):
            package.bundle(self.out, complete=True)
        self.assertFalse((self.out / package.BUNDLE).exists())
        with self.assertRaisesRegex(ValueError, "missing.*aarch64"):
            package.verify(self.out, complete=True)
        self.assertFalse(self.manifest.exists())
        matrix.write_text('{"native":[{"target":"x86_64-apple-darwin"}]}')
        with self.assertRaisesRegex(ValueError, "missing halo-universal"):
            package.verify(self.out, complete=True)
        package.bundle(self.out, complete=True)
        package.verify(self.out, complete=True, standalone=True)
        self.assertFalse(self.manifest.exists())
        package.verify(self.out, complete=True)
        matrix.write_text('{"native":[{"target":"x86_64-apple-darwin"},{"target":"x86_64-apple-darwin"}]}')
        with self.assertRaisesRegex(ValueError, "duplicate"):
            package.verify(self.out, complete=True)

    def test_bundle_is_reproducible_and_uses_exact_native_binaries(self):
        win = package.pack("x86_64-pc-windows-msvc", self.binary, self.out)
        self.binary.write_bytes(b"arm64")
        arm = package.pack("aarch64-unknown-linux-musl", self.binary, self.out)
        path = package.bundle(self.out)
        original = path.read_bytes()
        package.bundle(self.out)
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual(path.name, "halo-universal.zip")
        with zipfile.ZipFile(path) as archive:
            expected = {
                "halo-universal/halo": (0o755, b"#!/usr/bin/env bash\necho halo\n"),
                "halo-universal/halo.cmd": (0o755, b"@echo off\r\necho halo\r\n"),
                "halo-universal/halo.command": (0o755, b"#!/bin/bash\necho halo\n"),
                "halo-universal/halo.desktop": (0o755, b"[Desktop Entry]\nName=Halo\n"),
                "halo-universal/README.md": (0o644, package.readme()),
                "halo-universal/bin/halo-aarch64-unknown-linux-musl": (0o755, b"arm64"),
                "halo-universal/bin/halo-x86_64-pc-windows-msvc.exe": (0o755, b"dummy"),
            }
            self.assertEqual(archive.namelist(), list(expected))
            for name, (mode, content) in expected.items():
                info = archive.getinfo(name)
                self.assertEqual(info.create_system, 3)
                self.assertEqual(info.external_attr >> 16, 0o100000 | mode)
                self.assertEqual(archive.read(name), content)
        package.verify(self.out)
        checksums = "".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n"
                            for p in (arm, path, win)).encode("ascii")
        self.assertEqual(self.manifest.read_bytes(), checksums)
        package.bundle(self.out)
        self.binary.write_bytes(b"new payload")
        package.pack("aarch64-unknown-linux-musl", self.binary, self.out)
        for operation in (package.bundle, package.verify):
            with self.assertRaisesRegex(ValueError, "invalid contents.*aarch64"):
                operation(self.out)
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(self.manifest.read_bytes(), checksums)

    def test_bundle_rejects_missing_extra_changed_and_nonexecutable_members(self):
        package.pack("aarch64-linux-android", self.binary, self.out)
        path = package.bundle(self.out)
        files = list(package.members(path, path.read_bytes()))
        with self.assertWarnsRegex(UserWarning, "Duplicate name"):
            package.write_zip(path, files + [files[-1]])
        with self.assertRaisesRegex(ValueError, "duplicate"):
            package.verify(self.out)
        mutations = [files[:-1], files + [("other", 0o755, b"x")]]
        for index, (name, mode, data) in enumerate(files):
            mutations.append(files[:index] + [(name, mode, b"wrong")] + files[index+1:])
            mutations.append(files[:index] + [(name, 0o600, data)] + files[index+1:])
        for changed in mutations:
            package.write_zip(path, changed)
            with self.assertRaises(ValueError):
                package.verify(self.out)
            self.assertFalse(self.manifest.exists())

    def test_one_zip_checksum_and_full_manifest_are_independently_protected(self):
        package.pack("x86_64-pc-windows-msvc", self.binary, self.out)
        with self.assertRaisesRegex(ValueError, "missing halo-universal"):
            package.verify(self.out, standalone=True)
        bundle = package.bundle(self.out)
        published = package.verify(self.out, standalone=True)
        self.assertFalse(self.manifest.exists())
        self.assertEqual(published.name, "halo-universal.zip.sha256")
        expected = f"{hashlib.sha256(bundle.read_bytes()).hexdigest()}  halo-universal.zip\n".encode("ascii")
        self.assertEqual(published.read_bytes(), expected)
        package.bundle(self.out)
        self.assertFalse(self.manifest.exists())
        published.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "sha256 does not match"):
            package.verify(self.out)
        self.assertEqual(published.read_bytes(), b"changed")
        self.assertFalse(self.manifest.exists())
        published.write_bytes(expected)
        package.verify(self.out)
        self.assertEqual(len(self.manifest.read_bytes().splitlines()), 2)
        self.manifest.write_bytes(b"old")
        with self.assertRaisesRegex(ValueError, "SHA256SUMS does not match"):
            package.verify(self.out, standalone=True)
        self.assertEqual(published.read_bytes(), expected)
        self.assertEqual(self.manifest.read_bytes(), b"old")

    def test_malformed_platform_archive_blocks_bundle_creation(self):
        path = package.pack("aarch64-linux-android", self.binary, self.out)
        package.write_tar(path, [("halo", 0o755, b"missing manual")])
        with self.assertRaisesRegex(ValueError, "missing README"):
            package.bundle(self.out)
        self.assertFalse((self.out / package.BUNDLE).exists())

    def test_portable_preserves_launcher_resources_and_embeds_exact_binaries(self):
        launcher = package.ROOT / "launcher.com"
        launcher.write_bytes(b"MZqFpD='\nmock launcher")
        with zipfile.ZipFile(launcher, "a") as archive:
            archive.writestr(".symtab.amd64", b"symbol table", zipfile.ZIP_DEFLATED)
            archive.writestr(".cosmo", b"")
            prefix_size = archive.start_dir
        original = launcher.read_bytes()
        package.pack("x86_64-pc-windows-msvc", self.binary, self.out)
        self.binary.write_bytes(b"arm64")
        package.pack("aarch64-unknown-linux-musl", self.binary, self.out)
        matrix = package.ROOT / "scripts/targets.json"
        matrix.write_text('{"native":[{"target":"x86_64-pc-windows-msvc"}],'
                          '"static":[{"target":"aarch64-unknown-linux-musl"}]}')
        output = package.ROOT / "publish/Halo.exe"
        self.assertEqual(package.portable(self.out, launcher, output, complete=True), output)
        self.assertEqual(list(output.parent.iterdir()), [output])
        self.assertEqual(launcher.read_bytes(), original)
        self.assertTrue(output.read_bytes().startswith(original[:prefix_size]))
        self.assertFalse((self.out / package.BUNDLE).exists())
        self.assertFalse(self.manifest.exists())
        if os.name == "posix":
            self.assertEqual(output.stat().st_mode & 0o777, 0o755)
        with zipfile.ZipFile(output) as archive:
            self.assertIsNone(archive.testzip())
            self.assertEqual(len(archive.namelist()), 9)
            self.assertEqual(archive.read(".symtab.amd64"), b"symbol table")
            self.assertEqual(archive.read(".cosmo"), b"")
            self.assertEqual(archive.read("halo-universal/README.md"), package.readme())
            self.assertEqual(archive.read("halo-universal/bin/halo-x86_64-pc-windows-msvc.exe"), b"dummy")
            self.assertEqual(archive.read("halo-universal/bin/halo-aarch64-unknown-linux-musl"), b"arm64")
        another = package.ROOT / "another.exe"
        package.portable(self.out, launcher, another)
        self.assertEqual(another.read_bytes(), output.read_bytes())

    def test_portable_rejects_conflicts_and_preserves_existing_files(self):
        launcher = package.ROOT / "launcher.com"
        launcher.write_bytes(b"MZqFpD='\nplain launcher")
        package.pack("x86_64-apple-darwin", self.binary, self.out)
        output = package.ROOT / "Halo.exe"
        with self.assertRaisesRegex(ValueError, "Cosmopolitan"):
            package.portable(self.out, self.binary, output)
        self.assertFalse(output.exists())
        with self.assertRaises(FileExistsError):
            package.portable(self.out, launcher, self.binary)
        self.assertEqual(self.binary.read_bytes(), b"dummy")
        package.portable(self.out, launcher, output)
        self.assertTrue(output.read_bytes().startswith(launcher.read_bytes()))
        second = package.ROOT / "second.exe"
        with self.assertRaisesRegex(ValueError, "already contains"):
            package.portable(self.out, output, second)
        self.assertFalse(second.exists())

    def test_portable_checks_target_set_and_existing_manifests_before_writing(self):
        launcher = package.ROOT / "launcher.com"
        launcher.write_bytes(b"MZqFpD='\nmock launcher")
        package.pack("x86_64-apple-darwin", self.binary, self.out)
        matrix = package.ROOT / "scripts/targets.json"
        matrix.write_text('{"native":[{"target":"aarch64-apple-darwin"}]}')
        output = package.ROOT / "Halo.exe"
        with self.assertRaisesRegex(ValueError, "missing.*aarch64"):
            package.portable(self.out, launcher, output, complete=True)
        self.assertFalse(output.exists())
        package.bundle(self.out)
        checksum = package.verify(self.out, standalone=True)
        checksum.write_bytes(b"stale")
        with self.assertRaisesRegex(ValueError, "sha256 does not match"):
            package.portable(self.out, launcher, output)
        self.assertEqual(checksum.read_bytes(), b"stale")
        self.assertFalse(output.exists())


if __name__ == "__main__":
    unittest.main()
