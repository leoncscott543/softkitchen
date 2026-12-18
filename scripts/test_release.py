"""Drive release and retry paths against an in-memory GitHub, never a real repository."""

import contextlib
import hashlib
import io
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import release


TAG = "v0.1.0"
COMMIT = "b" * 40


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dist = Path(tmp.name)
        self.binary = self.dist / "Halo.exe"
        self.binary.write_bytes(b"MZqFexample")
        self.sums = self.dist / "SHA256SUMS"
        self.sha = hashlib.sha256(self.binary.read_bytes()).hexdigest()
        self.sums.write_bytes(f"{self.sha}  Halo.exe\n".encode())
        self.item = None
        self.tag = None
        self.files = {}
        self.writes = []
        self.interrupt = False
        env = SimpleNamespace(environ={"GITHUB_RUN_ID": "123"})
        self.enterContext(patch.object(release, "os", env))
        self.enterContext(patch.object(release, "api", self.api))
        self.enterContext(patch.object(release.subprocess, "run", self.run_gh))

    def api(self, path, data=None):
        if path.startswith("git/matching-refs/"):
            return [] if self.tag is None else [
                {"ref": f"refs/tags/{TAG}", "object": {"type": "commit", "sha": self.tag}}]
        if path.startswith("releases?"):
            return [self.item] if self.item else []
        if data:
            self.writes.append(path)
            if path == "releases":
                self.assertIsNone(self.item)
                self.assertTrue(data["draft"])
                self.item = dict(data, id=1, prerelease=False, assets=[], html_url="local-release")
            else:
                self.assertEqual(path, "releases/1")
                self.assertEqual(set(self.files), set(release.ASSETS))
                self.tag = self.item["target_commitish"]
                self.item.update(data)
        return self.item

    def run_gh(self, args, *, check, stdout=None):
        self.assertTrue(check)
        if args[:3] == ["gh", "release", "upload"]:
            self.assertTrue(self.item["draft"])
            self.assertNotIn("--clobber", args)
            for path in map(Path, args[6:]):
                self.assertNotIn(path.name, self.files)
                self.writes.append(path.name)
                self.files[path.name] = path.read_bytes()
                self.item["assets"].append({"id": len(self.files), "name": path.name, "state": "uploaded"})
                if self.interrupt:
                    self.interrupt = False
                    raise OSError("upload interrupted")
        else:
            self.assertEqual(args[:2], ["gh", "api"])
            asset_id = int(args[-1].split("/")[-1])
            stdout.write(self.files[self.item["assets"][asset_id - 1]["name"]])

    def test_publish_and_repeat_never_replace_an_asset(self):
        release.publish(TAG, COMMIT, self.dist)
        self.assertFalse(self.item["draft"])
        self.assertEqual(COMMIT, self.tag)
        release.publish(TAG, COMMIT, self.dist)
        self.assertEqual(self.writes, ["releases", "Halo.exe", "SHA256SUMS", "releases/1"])

    def test_resume_partial_upload(self):
        self.interrupt = True
        with self.assertRaises(OSError):
            release.publish(TAG, COMMIT, self.dist)
        self.assertTrue(self.item["draft"])
        self.assertIsNone(self.tag)
        release.publish(TAG, COMMIT, self.dist)
        self.assertFalse(self.item["draft"])
        self.assertEqual(self.writes.count("Halo.exe"), 1)

    def test_corrupt_draft_stays_private(self):
        self.interrupt = True
        with self.assertRaises(OSError):
            release.publish(TAG, COMMIT, self.dist)
        self.files["Halo.exe"] = b"different"
        with self.assertRaises(ValueError):
            release.publish(TAG, COMMIT, self.dist)
        self.assertTrue(self.item["draft"])
        self.assertIsNone(self.tag)
        self.assertEqual(self.writes, ["releases", "Halo.exe"])

    def test_refuse_unrelated_tag_draft_or_release(self):
        for self.tag in (COMMIT, "a" * 40):
            with self.assertRaises(ValueError):
                release.publish(TAG, COMMIT, self.dist)
        self.assertFalse(self.writes)
        self.tag = None
        self.interrupt = True
        with self.assertRaises(OSError):
            release.publish(TAG, COMMIT, self.dist)
        with self.assertRaises(ValueError):
            release.publish(TAG, "d" * 40, self.dist)
        self.item["body"] = "Manually prepared draft"
        with self.assertRaises(ValueError):
            release.publish(TAG, COMMIT, self.dist)
        self.assertEqual(self.writes, ["releases", "Halo.exe"])

    def test_check_rejects_additional_or_unverified_files(self):
        self.assertEqual(release.check(self.dist), self.sha)
        with self.assertRaises(ValueError):
            self.sums.write_bytes(self.sums.read_bytes() + b"ignored other file\n")
            release.check(self.dist)
        self.sums.write_bytes(f"{self.sha}  Halo.exe\n".encode())
        with self.assertRaises(ValueError):
            (self.dist / "project.halo").touch()
            release.check(self.dist)
        with self.assertRaises(ValueError):
            (self.dist / "project.halo").unlink()
            self.binary.write_bytes(b"MZqFtampered")
            release.check(self.dist)

    def test_wrong_event_branch_or_repository_never_writes(self):
        env = dict(GITHUB_REPOSITORY=release.REPO, GITHUB_REF="refs/heads/main",
                   GITHUB_REF_PROTECTED="true", GITHUB_EVENT_NAME="push")
        for key, invalid in (("GITHUB_EVENT_NAME", "pull_request"), ("GITHUB_REF", "refs/tags/v1"),
                             ("GITHUB_REF_PROTECTED", "false"), ("GITHUB_REPOSITORY", "other/fork")):
            with patch.dict(release.os.environ, {**env, key: invalid}), self.assertRaises(ValueError):
                release.main()
        self.assertFalse(self.writes)


if __name__ == "__main__":
    unittest.main()
