"""Run the delivery commands with a real, disposable Git remote and fake GitHub responses."""

from argparse import Namespace
import contextlib
import io
from pathlib import Path
import subprocess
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

    def test_status_sees_an_interrupted_claim_without_touching_work(self):
        # One remote reservation has no label yet. A second agent has a local checkout.
        git("push", "origin", "HEAD:refs/heads/feature/70-ui", "HEAD:refs/heads/feature/99")
        git("worktree", "add", "--quiet", "-b", "feature/8", "../private folder")
        Path("guide.md").write_text("not finished\n")
        git("add", "guide.md")
        before = (git("show-ref"), git("ls-remote", "origin"), git("diff", "--cached"),
                  git("worktree", "list", "--porcelain"))
        issues = [{"number": n, "title": f"Project {n}", "assignees": [], "labels": []}
                  for n in (7, 8, 70)]
        self.api.side_effect = [issues, []]
        with contextlib.redirect_stdout(io.StringIO()) as output:
            kitchen.status()
        self.assertEqual(output.getvalue().splitlines(), [
            "#7  Project 7", "    No claim seen", "#8  Project 8", "    feature/8 (local worktree)",
            "#70  Project 70", "    feature/70-ui (GitHub)"])
        self.assertEqual([c.args for c in self.api.call_args_list], [
            ("issues?state=open&per_page=100&page=1",), ("pulls?state=open&per_page=100&page=1",)])
        self.assertEqual(before, (git("show-ref"), git("ls-remote", "origin"), git("diff", "--cached"),
                                  git("worktree", "list", "--porcelain")))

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

    def test_single_branch_push_and_depth_one_follow(self):
        Path("scripts").mkdir()
        Path("scripts/release.py").touch()
        for patch_number in (0, 1):
            manifest = f'[package]\nversion = "0.1.{patch_number}"\n'
            Path("Cargo.toml").write_text(manifest, newline="\n")
            git("add", "scripts/release.py", "Cargo.toml")
            git("commit", "-m", "Version")
        release = git("rev-parse", "HEAD")
        Path("guide.md").write_text("next\n", newline="\n")
        git("commit", "-am", "Guide")
        git("push")
        latest = git("rev-parse", "HEAD")
        git("clone", "--config", "core.autocrlf=false", "--depth=1", "--single-branch",
            (self.root / "remote.git").as_uri(), "thin")
        with contextlib.chdir("thin"):
            for key in ("user.name", "user.email", "commit.gpgsign"):
                git("config", key, git("-C", "..", "config", key))
            self.assertFalse(git("status", "--porcelain"))
            policy = git("config", "--get-all", "remote.origin.fetch")
            git("switch", "-c", "feature/7")
            Path("guide.md").write_text("edit\n", newline="\n")
            kitchen.save("Edit", ["guide.md"])
            head = git("rev-parse", "HEAD")
            self.assertEqual(git("ls-remote", "origin", "refs/heads/feature/7").split()[0], head)
            self.assertEqual(kitchen.merge_plan(release), ((0, 1, 1), "success"))
            self.assertEqual(kitchen.merge_plan(latest), ((0, 1, 1), "skipped"))
            self.assertEqual(git("config", "--get-all", "remote.origin.fetch"), policy)
            self.assertEqual(git("rev-list", "--count", "main"), "1")
            self.assertEqual(git("rev-parse", "HEAD"), head)
            self.assertFalse(git("status", "--porcelain"))

    def parallel_features(self, conflict=False):
        def version(n):
            package = f'name = "sample"\nversion = "0.1.{n}"\n'
            Path("Cargo.toml").write_text("[package]\n" + package, newline="\n")
            Path("Cargo.lock").write_text("[[package]]\n" + package, newline="\n")

        version(0)
        git("add", "Cargo.toml", "Cargo.lock")
        git("commit", "-m", "first release")
        git("push")
        kitchen.start(Namespace(issue=7, title=None))
        with contextlib.chdir(self.root / "softkitchen-7"):
            version(1)
            Path("build.rs").write_text("// local feature\n", newline="\n")
            kitchen.save("second feature", ["build.rs", "Cargo.toml", "Cargo.lock"])
            old = git("rev-parse", "HEAD")
        version(1)
        Path("build.rs" if conflict else "halo.sh").write_text("# other feature\n", newline="\n")
        git("add", ".")
        git("commit", "-m", "first feature lands")
        git("push")
        self.enterContext(contextlib.chdir(self.root / "softkitchen-7"))
        return {"number": 12, "head": {"ref": "feature/7", "sha": old,
                                        "repo": {"full_name": kitchen.REPO}},
                "base": {"ref": "main"}, "draft": False, "auto_merge": {"merge_method": "merge"},
                "state": "open", "mergeable_state": "behind", "merged": False, "html_url": "pr/12"}

    def test_ship_rechecks_both_features_and_advances_the_patch(self):
        pr = self.parallel_features()
        old = pr["head"]["sha"]

        def response(route):
            if route == "pulls/12":
                head = git("rev-parse", "origin/feature/7")
                if head == old:
                    return pr
                return {**pr, "head": {"sha": head}, "merged": True, "merge_commit_sha": "landed"}
            if route == "rules/branches/main":
                return [{"type": "required_status_checks", "parameters": {
                    "strict_required_status_checks_policy": True,
                    "required_status_checks": [{"context": "Kitchen CI", "integration_id": 15368}]}}]
            self.assertIn("event=push&head_sha=landed", route)
            return {"workflow_runs": [{"id": 5, "status": "completed", "conclusion": "success",
                                       "html_url": "run/5"}]}

        def check():
            self.assertEqual(git("rev-parse", "origin/feature/7"), old)
            self.assertTrue(Path("build.rs").exists() and Path("halo.sh").exists())
            for name in ("Cargo.toml", "Cargo.lock"):
                self.assertIn('version = "0.1.2"', Path(name).read_text())

        self.api.side_effect = response
        with patch.object(kitchen, "check", side_effect=check) as tested, patch.object(kitchen, "delivery") as done:
            kitchen.follow(12, old, branch="feature/7")
            tested.assert_called_once()
            done.assert_called_once_with(5, "landed")
        for ref in (old, "origin/main"):
            git("merge-base", "--is-ancestor", ref, "origin/feature/7")

    def test_conflict_leaves_both_branches_and_worktree_untouched(self):
        pr = self.parallel_features(conflict=True)
        with self.assertRaises(subprocess.CalledProcessError):
            kitchen.refresh(pr, "feature/7")
        self.assertEqual(git("rev-parse", "HEAD"), pr["head"]["sha"])
        self.assertEqual(git("rev-parse", "origin/feature/7"), pr["head"]["sha"])
        self.assertEqual(git("status", "--porcelain"), "")
        self.assertEqual(Path("build.rs").read_text(), "// local feature\n")
        self.assertEqual(git("show", "origin/main:build.rs"), "# other feature")
        with self.assertRaises(ValueError):
            kitchen.push("feature/7", self.base)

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

    def test_attachments_stay_local_even_if_a_later_commit_removes_them(self):
        git("switch", "-c", "feature/7")
        attachment = Path("nested/.CoDeX-AtTaChMeNtS/note.md")
        attachment.parent.mkdir(parents=True)
        attachment.write_bytes(b"synthetic")
        with self.assertRaisesRegex(ValueError, "Refused"):
            kitchen.save("Refuse a local attachment", ["guide.md", str(attachment)])
        self.assertEqual(git("diff", "--cached", "--name-only"), "")
        self.assertEqual(git("rev-parse", "HEAD"), self.base)
        self.assertFalse(kitchen.private(".codex-attachments-guide.md"))
        git("add", "-f", "--", str(attachment))
        git("commit", "-m", "accidental attachment")
        git("rm", "--", str(attachment))
        git("commit", "-m", "delete attachment")
        with self.assertRaisesRegex(ValueError, "branch history"):
            kitchen.push("feature/7")
        self.assertFalse(git("ls-remote", "origin", "refs/heads/feature/7"))

    def test_private_inputs_are_checked_at_every_directory_depth(self):
        for part in (".codex-attachments", ".ssh", ".aws", ".gnupg", ".npmrc", ".netrc",
                     ".pypirc", "credentials", ".env.local", ".halo", "archive.halo", "server.key"):
            with self.subTest(part=part):
                self.assertTrue(kitchen.private(f"project/{part}/file"))
                self.assertTrue(kitchen.private(f"project/{part}"))
        self.assertFalse(kitchen.private("src/credentials.rs"))


class ReviewTest(unittest.TestCase):
    def setUp(self):
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.pr = {"node_id": "N", "head": {"sha": "head"}, "base": {"ref": "main"},
                   "number": 12, "draft": False, "auto_merge": None, "mergeable_state": "blocked",
                   "state": "open", "merged": False, "html_url": "pr/12"}
        self.api = self.enterContext(patch.object(kitchen, "api"))

    def test_status_separates_forks_and_shows_drafts_and_assignments(self):
        def pr(n, repo, draft=False, auto=False):
            head = {"ref": "feature/7", "repo": {"full_name": repo} if repo else None,
                    "label": repo.partition("/")[0] + ":feature/7"}
            return {**self.pr, "number": n, "head": head, "draft": draft,
                    "auto_merge": {"merge_method": "merge"} if auto else None}

        issue = {"number": 7, "title": "Try\x1b[2J this\nproject", "labels": [{"name": "in progress"}],
                 "assignees": [{"login": "chef"}]}
        first = [{"number": n, "pull_request": {}} for n in range(100, 200)]
        prs = [pr(9, kitchen.REPO, draft=True), pr(10, "guest/fork"), pr(11, ""),
               pr(12, kitchen.REPO, auto=True)]
        self.api.side_effect = [first, [issue], prs]
        refs = ["abc\trefs/heads/feature/7\n",
                "worktree private folder\x00HEAD abc\x00branch refs/heads/feature/7\x00\x00"]
        with patch.object(kitchen, "git", side_effect=refs), contextlib.redirect_stdout(io.StringIO()) as out:
            kitchen.status()
        self.assertIn("page=2", self.api.call_args_list[1].args[0])
        claimed, others = out.getvalue().split("Other open pull requests")
        self.assertNotIn("\x1b", claimed)
        self.assertNotIn("private folder", claimed)
        self.assertNotIn("#100", claimed)
        self.assertIn("@chef | in progress | feature/7 (GitHub, local worktree)", claimed)
        self.assertIn("PR #9 (draft)", claimed)
        self.assertIn("PR #12 (auto-merge)", claimed)
        self.assertNotIn("guest", claimed)
        self.assertIn("guest:feature/7", others)
        self.assertIn("PR #11 (open)", others)

    def test_status_never_reports_a_free_issue_after_a_failed_lookup(self):
        self.api.side_effect = [[{"number": 7}], []]
        with patch.object(kitchen, "git", side_effect=[RuntimeError("offline")]), \
                contextlib.redirect_stdout(io.StringIO()) as out, self.assertRaises(RuntimeError):
            kitchen.status()
        self.assertEqual(out.getvalue(), "")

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
            git_read.side_effect = ["false", old, old, "scripts/release.py"]
            kitchen.delivery(5, "docs")
            for inputs in ([old, old, ""], [new, old, "scripts/release.py"]):
                git_read.side_effect = ["false", *inputs]
                with self.assertRaises(ValueError):
                    kitchen.delivery(5, "release")
            for job in jobs:
                job["conclusion"] = "success"
            git_read.side_effect = ["false", new, old, "scripts/release.py"]
            kitchen.delivery(5, "release")
            jobs[-1]["conclusion"] = "skipped"
            git_read.side_effect = ["false", new, old, "scripts/release.py"]
            with self.assertRaises(ValueError):
                kitchen.delivery(5, "partial")

    def test_only_live_ship_can_update_the_same_active_pr(self):
        pr = {**self.pr, "head": {"sha": "head", "repo": {"full_name": kitchen.REPO}, "ref": "feature/7"},
              "mergeable_state": "behind", "auto_merge": {"merge_method": "merge"}}
        with patch.object(kitchen, "checked_head", return_value="tested") as check, \
                patch.object(kitchen, "require_gate"), patch.object(kitchen, "push") as push:
            self.api.return_value = pr
            with self.assertRaises(ValueError):
                kitchen.follow(12)
            for change in ({"auto_merge": None}, {"draft": True}, {"state": "closed"},
                           {"head": {**pr["head"], "sha": "another"}},
                           {"head": {**pr["head"], "ref": "feature/8"}},
                           {"head": {**pr["head"], "repo": {"full_name": "other/repo"}}}):
                self.api.return_value = {**pr, **change}
                with self.assertRaises(ValueError):
                    kitchen.follow(12, "head", branch="feature/7")
            check.assert_not_called()
            self.api.return_value = {**pr, "auto_merge": None}
            with self.assertRaisesRegex(ValueError, "paused"):
                kitchen.refresh(pr, "feature/7")
            check.assert_called_once()
            push.assert_not_called()


if __name__ == "__main__":
    unittest.main()
