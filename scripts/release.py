"""Publish the tested Halo application from protected main. Never replace a tag or asset."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

from version import number, version


REPO = "leoncscott543/softkitchen"
ASSETS = ("Halo.exe", "SHA256SUMS")


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check(directory):
    files = list(directory.iterdir())
    if ({p.name for p in files} != set(ASSETS)
            or any(p.is_symlink() or not p.is_file() for p in files)):
        raise ValueError("Expected only a regular Halo.exe and SHA256SUMS")
    binary = directory / ASSETS[0]
    with binary.open("rb") as stream:
        if stream.read(4) != b"MZqF":
            raise ValueError("Missing portable launcher")
    sha = digest(binary)
    if (directory / ASSETS[1]).read_bytes() != f"{sha}  Halo.exe\n".encode():
        raise ValueError("The checksum must describe exactly this Halo.exe")
    return sha


def api(path, data=None):
    args = ["gh", "api", f"repos/{REPO}/{path}"]
    if data is not None:
        args += ["--input", "-", "--method", "POST" if path == "releases" else "PATCH"]
    return json.loads(subprocess.check_output(args, input=None if data is None else json.dumps(data).encode()))


def tag_target(tag):
    refs = api(f"git/matching-refs/tags/{tag}")
    for ref in refs:
        if ref["ref"] == f"refs/tags/{tag}":
            if ref["object"]["type"] != "commit":
                raise ValueError(f"Refusing to reuse an annotated tag {tag}")
            return ref["object"]["sha"]
    return None


def find_release(tag):
    page = 1
    while True:
        releases = api(f"releases?per_page=100&page={page}")
        for item in releases:
            if item["tag_name"] == tag:
                return item
        if len(releases) < 100:
            return None
        page += 1


def verify_assets(release, directory, *, partial=False):
    assets = release["assets"]
    names = {item["name"] for item in assets}
    if len(assets) != len(names) or names - set(ASSETS):
        raise ValueError("Unexpected or duplicate release assets")
    missing = [name for name in ASSETS if name not in names]
    if missing and not partial:
        raise ValueError(f"Missing assets: {missing}")
    for item in assets:
        if item["state"] != "uploaded":
            raise ValueError(f"Unfinished upload for {item['name']}")
        # Download by ID so the check also works while this release is a draft.
        with tempfile.TemporaryFile() as copy:
            subprocess.run(["gh", "api", "-H", "Accept: application/octet-stream",
                            f"repos/{REPO}/releases/assets/{item['id']}"], stdout=copy, check=True)
            copy.seek(0)
            if hashlib.file_digest(copy, "sha256").hexdigest() != digest(directory / item["name"]):
                raise ValueError(f"GitHub has different bytes for {item['name']}")
    return missing


def publish(tag, commit, directory):
    sha = check(directory)
    marker = f"<!-- halo {commit} {sha} -->"
    existing = tag_target(tag)
    release = find_release(tag)
    if existing is not None and (existing != commit or not release):
        raise ValueError(f"Tag {tag} is already in use")
    if release is None:
        notes = (f"{marker}\nDownload **Halo.exe** below. Open it on Windows or run "
                 f"`chmod u+x ./Halo.exe && sh ./Halo.exe` on Linux or macOS. "
                 f"[Read the guide](https://github.com/{REPO}/blob/{commit}/halo/RELEASE.md).\n\n"
                 f"SHA-256 · `{sha}`\n\n"
                 f"[Source](https://github.com/{REPO}/commit/{commit}) · "
                 f"[Build and tests](https://github.com/{REPO}/actions/runs/{os.environ['GITHUB_RUN_ID']})")
        release = api("releases", {"tag_name": tag, "name": f"Halo {tag}", "target_commitish": commit,
                                   "draft": True, "generate_release_notes": True, "body": notes})
    if (release["target_commitish"] != commit or marker not in (release["body"] or "")
            or release["prerelease"]):
        raise ValueError(f"Refusing to change a different release for {tag}")

    if release["draft"]:
        missing = verify_assets(release, directory, partial=True)
        if missing:
            subprocess.run(["gh", "release", "upload", tag, "--repo", REPO,
                            *(str(directory / name) for name in missing)], check=True)
        draft = api(f"releases/{release['id']}")
        if (not draft["draft"] or draft["tag_name"] != tag or draft["target_commitish"] != commit
                or marker not in draft["body"] or tag_target(tag) not in (None, commit)):
            raise ValueError("Draft or tag changed during upload")
        verify_assets(draft, directory)
        # Semantic version order keeps an older, slower build from replacing the latest.
        release = api(f"releases/{release['id']}", {"draft": False, "make_latest": "legacy"})
    else:
        verify_assets(release, directory)
    if release["draft"] or tag_target(tag) != commit:
        raise ValueError("Publication did not produce the expected tag")
    print(f"{release['html_url']}  {sha}")


def main():
    env = os.environ
    if (env["GITHUB_REPOSITORY"] != REPO or env["GITHUB_EVENT_NAME"] != "push"
            or env["GITHUB_REF"] != "refs/heads/main" or env["GITHUB_REF_PROTECTED"] != "true"):
        raise ValueError("Releases require a protected main push")
    commit = env["GITHUB_SHA"]
    if not re.fullmatch("[a-f0-9]{40}", commit):
        raise ValueError("Expected a full commit ID")
    tag = "v" + number(version(Path("Cargo.toml").read_text(encoding="utf-8")))
    if tag != env["HALO_TAG"]:
        raise ValueError("Planned version differs from Cargo.toml")
    publish(tag, commit, Path("publish"))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, KeyError) as error:
        raise SystemExit(str(error)) from error
