"""Ship one Softkitchen issue from its own Git worktree. Run from the project root."""

import argparse
import functools
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

import version


REPO = "leoncscott543/softkitchen"
OWNER = REPO.split("/")[0]
ORIGINS = {f"{prefix}{REPO}{suffix}" for prefix in
           ("https://github.com/", "git@github.com:", "ssh://git@github.com/") for suffix in ("", ".git")}
BRANCH = re.compile(r"feature/([1-9][0-9]*)(?:-[a-z0-9-]+)?")
git = version.git


def run(*args):
    print("+", *args, flush=True)
    subprocess.run(args, check=True)


def upstream():
    for flags in ([], ["--push"]):
        urls = git("remote", "get-url", *flags, "--all", "origin").splitlines()
        if len(urls) != 1 or urls[0] not in ORIGINS:
            raise ValueError(f"Expected a single origin at github.com/{REPO}. Use ordinary Git for a fork.")
    if git("rev-parse", "--show-prefix").strip():
        raise ValueError("Run from the worktree root.")


@functools.cache
def token():
    # Use the existing sign-in only for the fixed GitHub API host. Never persist it.
    if value := os.getenv("GH_TOKEN") or os.getenv("GITHUB_TOKEN"):
        return value
    if shutil.which("gh"):
        auth = subprocess.run(["gh", "auth", "token", "--hostname", "github.com"],
                              capture_output=True, text=True)
        if not auth.returncode and auth.stdout.strip():
            return auth.stdout.strip()
    request = f"protocol=https\nhost=github.com\npath={REPO}.git\n\n"
    auth = subprocess.run(["git", "-c", "credential.interactive=false", "credential", "fill"],
                          input=request, text=True, capture_output=True,
                          env={**os.environ, "GIT_TERMINAL_PROMPT": "0"})
    if not auth.returncode:
        for line in auth.stdout.splitlines():
            if line.startswith("password=") and line[9:]:
                return line[9:]
    raise ValueError("Sign in to github.com with Git or gh before shipping.")


def api(route, data=None, method=None):
    path = "graphql" if route == "graphql" else f"repos/{REPO}/{route}"
    request = urllib.request.Request(
        "https://api.github.com/" + path, method=method,
        data=None if data is None else json.dumps(data).encode(),
        headers={"Accept": "application/vnd.github+json", "Content-Type": "application/json",
                 "User-Agent": "Softkitchen", "X-GitHub-Api-Version": "2022-11-28"})
    request.add_unredirected_header("Authorization", "Bearer " + token())
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            result = json.load(response)
    except urllib.error.HTTPError as error:
        raise ValueError(f"GitHub {error.code} on {route}. {error.reason}") from error
    if route == "graphql" and result.get("errors"):
        raise ValueError(result["errors"][0]["message"])
    return result


def feature():
    name = git("branch", "--show-current").strip()
    match = BRANCH.fullmatch(name)
    if not match:
        raise ValueError("Use the feature worktree created by 'start'.")
    return name, int(match[1])


def open_items(resource):
    page = 1
    while True:
        items = api(f"{resource}?state=open&per_page=100&page={page}")
        yield from items
        if len(items) < 100:
            return
        page += 1


def status():
    # Read every source before printing. A failed lookup cannot make a task look free.
    issues = {i["number"]: i for i in open_items("issues") if "pull_request" not in i}
    pulls = {p["number"]: p for p in open_items("pulls")}
    refs = git("ls-remote", "--heads", "origin", "refs/heads/feature/*")
    worktrees = git("worktree", "list", "--porcelain", "-z")
    remote = {row.split("\trefs/heads/", 1)[1] for row in refs.split("\n") if row}
    local = {row.removeprefix("branch refs/heads/") for row in worktrees.split("\0")
             if row.startswith("branch refs/heads/feature/")}

    def show(line):
        # Public titles can contain control characters. Keep each record on one line.
        print("".join(char if char.isprintable() else " " for char in line))

    claims = {f"feature/{n}": [] for n in issues}
    for branch in sorted(remote | local):
        key = branch.partition("-")[0]
        if key in claims:
            where = [name for name, refs in (("GitHub", remote), ("local worktree", local)) if branch in refs]
            claims[key].append(f"{branch} ({', '.join(where)})")

    reviews = {key: [] for key in claims}
    others = []
    for number, pr in sorted(pulls.items()):
        head = pr["head"]
        key = head["ref"].partition("-")[0]
        state = "draft" if pr["draft"] else "auto-merge" if pr.get("auto_merge") else "open"
        detail = f"PR #{number} ({state}) {head['label']} -> {pr['base']['ref']}"
        if (head["repo"] or {}).get("full_name") == REPO and key in claims:
            reviews[key].append(detail)
        else:
            others.append(detail)

    for number, issue in sorted(issues.items()):
        show(f"#{number}  {issue['title']}")
        details = ["@" + a["login"] for a in issue["assignees"]]
        if any(label["name"] == "in progress" for label in issue["labels"]):
            details.append("in progress")
        key = f"feature/{number}"
        details.extend(claims[key])
        if details or not reviews[key]:
            show("    " + (" | ".join(details) or "No claim seen"))
        for detail in reviews[key]:
            show("    " + detail)
    if others:
        print("Other open pull requests")
        for detail in others:
            show("    " + detail)
    if not issues and not pulls:
        print("No open issues or pull requests.")


def start(args):
    if args.title:
        if not args.goal or not args.goal.strip():
            raise ValueError("Give the new issue an observable --goal.")
        issue = api("issues", {"title": args.title, "body": args.goal, "labels": ["feature"]})
        print(issue["html_url"], flush=True)
    else:
        issue = api(f"issues/{args.issue}")
    if issue["state"] != "open" or "pull_request" in issue:
        raise ValueError("Choose an open issue.")
    number = issue["number"]
    branch = f"feature/{number}"
    dest = Path.cwd().parent / f"softkitchen-{number}"
    refs = api(f"git/matching-refs/heads/{branch}")
    if (dest.exists() or any(ref["ref"].removeprefix("refs/heads/").split("-")[0] == branch for ref in refs)
            or any(label["name"] == "in progress" for label in issue["labels"])):
        raise ValueError(f"Check ownership of #{number}, {branch} and {dest} before joining this task.")
    run("git", "fetch", "origin", "refs/heads/main:refs/remotes/origin/main")
    sha = git("rev-parse", "origin/main").strip()
    # GitHub accepts exactly one create for a ref, even if two agents race.
    api("git/refs", {"ref": f"refs/heads/{branch}", "sha": sha})
    print(f"Reserved {branch} for #{number} at {sha}. Worktree: {dest}", flush=True)
    run("git", "worktree", "add", "--no-track", "-b", branch, str(dest), sha)
    api(f"issues/{number}/labels", {"labels": ["in progress"]})
    print(f"Continue in {dest}")


LOCAL_NAMES = {".codex-attachments", ".git", ".ssh", ".aws", ".gnupg", ".npmrc", ".netrc",
               ".pypirc", "credentials", "captures", "target", "artifacts", "build"}


def private(path):
    # Check every component, both for named saves and for earlier commits.
    return any(part in LOCAL_NAMES
               or part.startswith((".env", "id_rsa", "id_ed25519"))
               or part.endswith((".halo", ".pem", ".key", ".p12", ".pfx", ".dmp", ".pdb"))
               for part in Path(path).as_posix().lower().split("/"))


def named_files(paths):
    for path in paths:
        p = Path(path)
        if (p.anchor or ".." in p.parts or not p.name or p.is_dir() or private(path)
                or p.is_symlink() or p.resolve() != (Path.cwd() / p).absolute()
                or (not p.exists() and git("--literal-pathspecs", "ls-files", "-z", "--", path)
                    != p.as_posix() + "\0")):
            raise ValueError(f"Name individual project files only. Refused {path}.")


def save(message, files):
    branch, _ = feature()
    if git("diff", "--cached", "--name-only", "-z"):
        raise ValueError("The index already has staged changes. Inspect it before saving.")
    named_files(files)
    run("git", "--literal-pathspecs", "add", "--", *files)
    run("git", "diff", "--cached", "--check")
    run("git", "--literal-pathspecs", "commit", "-m", message, "--", *files)
    push(branch)


def push(branch, verified=None):
    # A file deleted in a later commit would still be public in the branch history.
    head = git("rev-parse", "HEAD").strip()
    if feature()[0] != branch or (verified and head != verified):
        raise ValueError("The branch moved before the push.")
    paths = git("log", "--format=", "--name-only", "-z", "--no-renames",
                "--diff-merges=first-parent", f"origin/main..{head}")
    for path in filter(None, paths.split("\0")):
        if private(path):
            raise ValueError(f"Private or generated path in branch history: {path}")
    run("git", "push", "origin", f"{head}:refs/heads/{branch}")
    # A single-branch clone may track only main. Respect its existing fetch policy.
    tracking = git("for-each-ref", "--format=%(objectname)", f"refs/remotes/origin/{branch}").strip()
    if tracking == head:
        run("git", "branch", "--set-upstream-to", f"origin/{branch}", branch)


def check():
    run("cargo", "fmt", "--all", "--check")
    run("cargo", "clippy", "--locked", "--all-targets", "--", "-D", "warnings")
    run("cargo", "test", "--locked")
    run(sys.executable, "-B", "halo/test_kernel.py")
    run(sys.executable, "-B", "-m", "unittest", "discover", "-s", "scripts", "-p", "test_*.py")
    run("cargo", "build", "--locked", "--release", "--bin", "halo")
    folder = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release"
    binary = folder / ("halo.exe" if os.name == "nt" else "halo")
    run(sys.executable, "-B", "halo/test_cli.py", str(binary), "-v")


def clean():
    if git("status", "--porcelain", "-z"):
        raise ValueError("Finish the worktree's changes before shipping. Use 'save' for named files.")


def carry_issue(issue, pr):
    # Add missing categories, preserving other labels and any PR-specific milestone.
    labels = {item["name"] for item in issue["labels"]} - {"in progress"}
    missing = labels - {item["name"] for item in pr["labels"]}
    route = f"issues/{pr['number']}"
    if missing:
        api(route + "/labels", {"labels": sorted(missing)})
    milestone = issue["milestone"]
    if milestone and milestone["state"] == "open" and pr["milestone"] is None:
        api(route, {"milestone": milestone["number"]}, "PATCH")


def pull(branch, number, proof, draft):
    route = f"pulls?head={OWNER}:{branch}&base=main&state=all"
    prs = [p for p in api(route) if p["head"]["repo"] and p["head"]["repo"]["full_name"] == REPO]
    if len(prs) > 1 or (prs and prs[0]["state"] != "open"):
        raise ValueError("That branch already has a closed or ambiguous PR. Inspect its history.")
    issue = api(f"issues/{number}")
    if issue["state"] != "open" or "pull_request" in issue:
        raise ValueError("Shipping requires an open issue. Check with its owner.")
    if prs:
        pr = prs[0]
        if pr["draft"] and not draft:
            raise ValueError("The PR is a draft. Mark it ready when the owner is finished, then ship.")
        if draft and not pr["draft"]:
            raise ValueError("The existing PR is already ready for review.")
    else:
        body = f"Closes #{number}\n\n## How I checked it\n\n{proof.strip()}\n"
        pr = api("pulls", {"head": branch, "base": "main", "title": issue["title"],
                           "body": body, "draft": draft})
    print(pr["html_url"], flush=True)
    if pr["head"]["sha"] != git("rev-parse", "HEAD").strip():
        raise ValueError("The remote branch changed. Check its owner before updating the PR.")
    carry_issue(issue, pr)
    return api(f"pulls/{pr['number']}")


def arm(pr, head):
    if pr["head"]["sha"] != head or pr["base"]["ref"] != "main" or pr["draft"]:
        raise ValueError("The PR changed. Inspect the current head and base before shipping.")
    if pr["auto_merge"]:
        return
    if pr["mergeable_state"] == "clean":
        result = api(f"pulls/{pr['number']}/merge", {"sha": head, "merge_method": "merge"}, "PUT")
        if not result["merged"]:
            raise ValueError("GitHub did not merge the verified commit.")
    else:
        query = """mutation ($id: ID!, $head: GitObjectID!) {
          enablePullRequestAutoMerge(input: {pullRequestId:$id, expectedHeadOid:$head, mergeMethod:MERGE})
          { pullRequest { number } }
        }"""
        api("graphql", {"query": query, "variables": {"id": pr["node_id"], "head": head}})


def checked_head(branch, previous=None):
    clean()
    if feature()[0] != branch or (previous and git("rev-parse", "HEAD").strip() != previous):
        raise ValueError("The local branch changed. Check with its owner.")
    run("git", "fetch", "origin", "refs/heads/main:refs/remotes/origin/main")
    base = git("rev-parse", "origin/main").strip()
    if git("merge-base", base, "HEAD").strip() != base:
        run("git", "merge-tree", "--write-tree", "HEAD", base)
        run("git", "merge", "--no-edit", base)
    elif previous:
        raise ValueError("GitHub reports a stale PR but this branch already contains main.")
    paths = version.changes(base)
    if not paths:
        raise ValueError("There are no changes to ship.")
    run("git", "diff", "--check", base, "HEAD")
    before = version.version(git("show", f"{base}:Cargo.toml"))
    prepared = version.prepare(before, paths)
    if prepared:
        run("git", "commit", "-m", "Prepare the Halo patch release", "--", *prepared)
    head = git("rev-parse", "HEAD").strip()
    check()
    clean()
    if git("rev-parse", "HEAD").strip() != head or feature()[0] != branch:
        raise ValueError("The worktree moved during verification.")
    return head


def require_gate():
    # Refuse to bypass a missing gate even if the local account is an admin.
    rules = api("rules/branches/main")
    if not any(r["type"] == "required_status_checks" and r["parameters"]["strict_required_status_checks_policy"]
               and any(c["context"] == "Kitchen CI" and c["integration_id"] == 15368
                       for c in r["parameters"]["required_status_checks"]) for r in rules):
        raise ValueError("Kitchen CI must be required on main before automatic merge.")


def ship(args):
    branch, number = feature()
    if not args.proof.strip():
        raise ValueError("Describe what you ran and what you observed.")
    head = checked_head(branch)
    push(branch, head)
    pr = pull(branch, number, args.proof, args.draft)
    if args.draft:
        return
    require_gate()
    arm(pr, head)
    if not args.detach:
        follow(pr["number"], head, branch=branch)


def refresh(pr, branch):
    # Only the shipping process owns this worktree. A separate 'follow' is an observer.
    def active(item):
        return (item["state"] == "open" and not item["draft"] and item["auto_merge"]
                and item["base"]["ref"] == "main" and item["head"]["ref"] == branch
                and (item["head"]["repo"] or {}).get("full_name") == REPO
                and item["head"]["sha"] == pr["head"]["sha"])

    if not active(pr):
        raise ValueError(f"Check ownership and automatic merge on {pr['html_url']}")
    print("Another PR landed. Checking the combined work before pushing.", flush=True)
    head = checked_head(branch, pr["head"]["sha"])
    require_gate()
    current = api(f"pulls/{pr['number']}")
    if not active(current):
        raise ValueError("The PR changed or automatic merge was paused during verification.")
    push(branch, head)
    return head


def release_jobs(sha, *repo):
    # A workflow can be green with skipped jobs. Check the version at the
    # merge itself, even if a second feature has since landed on main.
    current = version.version(git(*repo, "show", f"{sha}:Cargo.toml"))
    previous = version.version(git(*repo, "show", f"{sha}^:Cargo.toml"))
    first = not git(*repo, "ls-tree", "--name-only", f"{sha}^", "--", "scripts/release.py")
    return current, "success" if first or current > previous else "skipped"


def merge_plan(sha):
    if git("rev-parse", "--is-shallow-repository").strip() == "true":
        # Fetch the merge and its parents without moving the caller's shallow boundary.
        with tempfile.TemporaryDirectory() as scratch:
            run("git", "init", "--quiet", "--bare", scratch)
            origin = git("remote", "get-url", "origin").strip()
            run("git", "-C", scratch, "fetch", "--no-tags", "--depth=2", origin, sha)
            return release_jobs(sha, "-C", scratch)
    run("git", "fetch", "origin", "refs/heads/main:refs/remotes/origin/main")
    return release_jobs(sha)


def delivery(run_id, sha):
    current, expected = merge_plan(sha)
    jobs = api(f"actions/runs/{run_id}/jobs?per_page=100")["jobs"]
    results = {job["name"]: job["conclusion"] for job in jobs}
    if results.get("Kitchen CI") != "success":
        raise ValueError("Missing Kitchen CI result for the merge.")
    for name in ("Attest the tested binary", "Publish Halo", "Verify the public download"):
        if results.get(name) != expected:
            raise ValueError(f"{name} expected {expected}, got {results.get(name)}.")
    print("Verified main", sha)
    if expected == "success":
        print(f"Verified download https://github.com/{REPO}/releases/tag/v{version.number(current)}")


def follow(number, expected=None, timeout=5400, *, branch=None):
    deadline = time.monotonic() + timeout
    previous = None
    while time.monotonic() < deadline:
        pr = api(f"pulls/{number}")
        head = pr["head"]["sha"]
        expected = expected or head
        if head != expected or pr["base"]["ref"] != "main":
            raise ValueError("PR head or base changed. Verify the new revision.")
        if pr["merged"]:
            event, sha = "push", pr["merge_commit_sha"]
        elif pr["mergeable_state"] == "behind" and branch:
            expected = refresh(pr, branch)
            continue
        elif pr["state"] != "open" or pr["draft"] or pr["mergeable_state"] in {"dirty", "behind"}:
            raise ValueError(f"PR #{number} needs attention: {pr['html_url']}")
        else:
            event, sha = "pull_request", head
        runs = api(f"actions/workflows/halo.yml/runs?event={event}&head_sha={sha}")["workflow_runs"]
        if runs:
            latest = max(runs, key=lambda item: item["id"])
            state = (event, sha, latest["status"], latest["conclusion"], latest["html_url"])
            if state != previous:
                print(*state, flush=True)
                previous = state
            if latest["status"] == "completed":
                if latest["conclusion"] != "success":
                    raise ValueError(f"Inspect the failed or cancelled run at {latest['html_url']}")
                if pr["merged"]:
                    delivery(latest["id"], sha)
                    return
        time.sleep(20)
    raise ValueError(f"Still waiting. Resume with python scripts/kitchen.py follow {number}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("status", help="show open issues, feature branches, local worktrees and pull requests")
    start_cmd = commands.add_parser("start", help="reserve one issue and create a sibling worktree")
    issue = start_cmd.add_mutually_exclusive_group(required=True)
    issue.add_argument("issue", nargs="?", type=int)
    issue.add_argument("--title", help="open a new issue")
    start_cmd.add_argument("--goal", help="acceptance criteria for a new issue")
    checkpoint = commands.add_parser("save", help="commit and push named files on this feature")
    checkpoint.add_argument("-m", "--message", required=True)
    checkpoint.add_argument("files", nargs="+")
    commands.add_parser("check", help="exercise the local source, kernel and CLI without publishing")
    publish = commands.add_parser("ship", help="verify, open a PR, enable guarded merge and follow delivery")
    publish.add_argument("--proof", required=True, help="public observations for the PR")
    publish.add_argument("--draft", action="store_true", help="open for inspection without merging")
    publish.add_argument("--detach", action="store_true", help="return after enabling GitHub auto-merge")
    watch = commands.add_parser("follow", help="follow a PR and its resulting main build")
    watch.add_argument("pr", type=int)
    args = parser.parse_args()
    if args.action == "check":
        check()
        return
    upstream()
    if args.action == "status":
        status()
    elif args.action == "start":
        start(args)
    elif args.action == "save":
        save(args.message, args.files)
    elif args.action == "ship":
        ship(args)
    else:
        follow(args.pr)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error)) from error
