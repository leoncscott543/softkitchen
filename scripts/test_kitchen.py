"""Run the delivery commands with a real, disposable Git remote and fake GitHub responses."""

from argparse import Namespace
import contextlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import kitchen


def git(*args):
    return kitchen.git(*args).strip()


class WorktreeTest(unittest.TestCase):
    def setUp(self):
        folder = self.enterContext(tempfile.TemporaryDirectory())
        self.root = Path(folder).resolve()
        self.enterContext(contextlib.chdir(self.root))
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        git("init", "--bare", "--initial-branch=main", "remote.git")
        git("init", "--initial-branch=main", "source")
        self.enterContext(contextlib.chdir(self.root / "source"))
        for key, value in (("user.name", "Test"), ("user.email", "test@example.org"),
                           ("commit.gpgsign", "false"), ("core.autocrlf", "false")):
            git("config", key, value)
        git("remote", "add", "origin", str(self.root / "remote.git"))
        Path("guide.md").write_text("start\n", newline="\n")
        git("add", "guide.md")
        git("commit", "-m", "baseline")
        git("push", "-u", "origin", "main")
        self.base = git("rev-parse", "HEAD")
        self.api = self.enterContext(patch.object(kitchen, "api", side_effect=self.request))
        self.claims = []

    def request(self, route, data=None):
        if route == "issues/7":
            return {"number": 7, "title": "Keep the prior run", "state": "open", "labels": []}
        if route == "git/matching-refs/heads/feature/7":
            return [{"ref": ref} for ref in self.claims]
        if route == "git/refs":
            git("--git-dir", str(self.root / "remote.git"), "update-ref",
                data["ref"], data["sha"], "0" * 40)
            self.claims.append(data["ref"])
            return {}
        if route == "issues/7/labels":
            self.assertEqual(data["labels"], ["in progress"])
            return []
        self.fail(route)

    def test_two_agents_cannot_reserve_the_same_issue(self):
        Path("guide.md").write_text("unfinished\n")
        kitchen.start(Namespace(issue=7, title=None))
        self.assertEqual(Path("guide.md").read_text(), "unfinished\n")
        self.assertEqual(git("branch", "--show-current"), "main")
        with self.assertRaises(ValueError):
            kitchen.start(Namespace(issue=7, title=None))
        self.assertEqual(self.claims, ["refs/heads/feature/7"])
        with contextlib.chdir(self.root / "softkitchen-7"):
            self.assertEqual(Path("guide.md").read_text(), "start\n")
            self.assertEqual(kitchen.feature(), ("feature/7", 7))
            Path("guide.md").write_text("done\n", newline="\n")
            Path("other").write_text("another agent")
            kitchen.save("Describe recovery", ["guide.md"])
            self.assertEqual(git("status", "--porcelain"), "?? other")
            self.assertEqual(git("rev-parse", "HEAD"), git("rev-parse", "origin/feature/7"))
            self.assertEqual(git("rev-parse", "origin/main"), self.base)

    def test_refuse_foreign_remotes_staged_work_or_broad_paths(self):
        with self.assertRaises(ValueError):
            kitchen.upstream()
        with self.assertRaises(ValueError):
            kitchen.save("Do not commit main", ["guide.md"])
        git("switch", "-c", "feature/7")
        for file in (".", "..", "../source/guide.md", ".env", "trace.halo", "secret.pem", "target/app"):
            with self.subTest(file=file), self.assertRaises(ValueError):
                kitchen.save("No", [file])
        Path("other").touch()
        git("add", "other")
        with self.assertRaises(ValueError):
            kitchen.save("No", ["guide.md"])
        self.assertEqual(git("diff", "--cached", "--name-only"), "other")
        self.assertEqual(git("rev-parse", "HEAD"), self.base)

    def test_deleting_a_capture_does_not_make_history_safe_to_push(self):
        git("switch", "-c", "feature/7")
        Path("local.halo").touch()
        git("add", "-f", "local.halo")
        git("commit", "-m", "accidental capture")
        git("rm", "local.halo")
        git("commit", "-m", "remove capture")
        with self.assertRaises(ValueError):
            kitchen.push("feature/7")
        self.assertFalse(git("ls-remote", "origin", "refs/heads/feature/7"))


class ReviewTest(unittest.TestCase):
    def setUp(self):
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.pr = {"node_id": "N", "head": {"sha": "head"}, "base": {"ref": "main"},
                   "number": 12, "draft": False, "auto_merge": None, "mergeable_state": "blocked",
                   "state": "open", "merged": False, "html_url": "pr/12"}
        self.api = self.enterContext(patch.object(kitchen, "api"))

    def test_add_issue_context_without_overwriting_reviewers(self):
        issue = {"labels": [{"name": "delivery"}, {"name": "feature"}, {"name": "in progress"}],
                 "milestone": {"number": 3, "state": "open"}}
        pr = {**self.pr, "labels": [{"name": "feature"}, {"name": "reviewed"}], "milestone": None}
        kitchen.carry_issue(issue, pr)
        self.assertEqual([c.args for c in self.api.call_args_list], [
            ("issues/12/labels", {"labels": ["delivery"]}),
            ("issues/12", {"milestone": 3}, "PATCH"),
        ])
        self.api.reset_mock()
        pr["labels"].append({"name": "delivery"})
        pr["milestone"] = {"number": 4}
        kitchen.carry_issue(issue, pr)
        self.api.assert_not_called()
        pr["milestone"] = None
        issue["milestone"]["state"] = "closed"
        kitchen.carry_issue(issue, pr)
        self.api.assert_not_called()

    def test_closed_issue_cannot_open_another_pull_request(self):
        self.api.side_effect = [[], {"state": "closed", "title": "Paused"}]
        with self.assertRaisesRegex(ValueError, "open issue"):
            kitchen.pull("feature/7", 7, "Reproduced", False)
        self.assertEqual(self.api.call_count, 2)

    def test_automatic_merge_is_bound_to_verified_head(self):
        kitchen.arm(self.pr, "head")
        self.assertEqual(self.api.call_args.args[0], "graphql")
        self.assertEqual(self.api.call_args.args[1]["variables"], {"head": "head", "id": "N"})
        self.api.reset_mock()
        with self.assertRaises(ValueError):
            kitchen.arm(self.pr, "moved")
        with self.assertRaises(ValueError):
            kitchen.arm({**self.pr, "draft": True}, "head")
        self.api.assert_not_called()
        self.api.return_value = {"merged": True}
        kitchen.arm({**self.pr, "mergeable_state": "clean"}, "head")
        self.api.assert_called_once_with("pulls/12/merge", {"sha": "head", "merge_method": "merge"}, "PUT")

    def test_wait_for_merged_commit_and_fail_on_red_delivery(self):
        def outcomes(conclusion):
            return {"workflow_runs": [{"id": 5, "status": "completed", "conclusion": conclusion,
                                       "html_url": "run/5"}]}
        merged = {**self.pr, "merged": True, "merge_commit_sha": "landed"}
        self.api.side_effect = [self.pr, outcomes("success"), merged, outcomes("failure")]
        with patch.object(kitchen.time, "sleep"), self.assertRaises(ValueError):
            kitchen.follow(12, "head")
        self.assertIn("event=push&head_sha=landed", self.api.call_args.args[0])
        self.api.side_effect = [merged]
        with self.assertRaises(ValueError):
            kitchen.follow(12, "another")
        self.api.side_effect = [merged, outcomes("success")]
        with patch.object(kitchen, "delivery") as verify:
            kitchen.follow(12, "head")
            verify.assert_called_once_with(5, "landed")

    def test_green_workflow_cannot_hide_a_missing_public_download(self):
        jobs = [{"name": name, "conclusion": "skipped"} for name in
                ("Attest the tested binary", "Publish Halo", "Verify the public download")]
        self.api.return_value = {"jobs": jobs + [{"name": "Kitchen CI", "conclusion": "success"}]}
        old = '[package]\nversion="0.1.0"'
        new = '[package]\nversion="0.1.1"'
        with patch.object(kitchen, "run"), patch.object(kitchen, "git") as git_read:
            git_read.side_effect = [old, old, "scripts/release.py"]
            kitchen.delivery(5, "docs")
            for inputs in ([old, old, ""], [new, old, "scripts/release.py"]):
                git_read.side_effect = inputs
                with self.assertRaises(ValueError):
                    kitchen.delivery(5, "release")
            for job in jobs:
                job["conclusion"] = "success"
            git_read.side_effect = [new, old, "scripts/release.py"]
            kitchen.delivery(5, "release")
            jobs[-1]["conclusion"] = "skipped"
            git_read.side_effect = [new, old, "scripts/release.py"]
            with self.assertRaises(ValueError):
                kitchen.delivery(5, "partial")


if __name__ == "__main__":
    unittest.main()
