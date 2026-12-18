"""Plan a Halo build from the merge diff. Only 'prepare' edits version files."""

import argparse
from pathlib import Path
import re
import subprocess
import tomllib


def git(*args):
    return subprocess.check_output(["git", *args]).decode("utf-8", "surrogateescape")


def version(manifest):
    value = tomllib.loads(manifest)["package"]["version"]
    if not re.fullmatch(r"(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}", value, re.ASCII):
        raise ValueError("Halo releases need MAJOR.MINOR.PATCH without leading zeros")
    return tuple(map(int, value.split(".")))


def number(parts):
    return ".".join(map(str, parts))


def ships(path):
    """Files that enter the application or change how it is built."""
    if path.startswith(("halo/lab/", "halo/fixtures/")):
        return False
    return (path in {"Cargo.toml", "Cargo.lock", "build.rs", "halo.sh", "halo/RELEASE.md",
                     "LICENSE-MIT", "LICENSE-APACHE", "scripts/package.py", "scripts/targets.json"}
            or path.startswith(".cargo/")
            or path.startswith("halo/") and path.endswith((".rs", ".ico"))
            or path.startswith("scripts/") and path.endswith((".sh", ".command", ".c", ".patch",
                                                               ".desktop", "/halo.cmd")))


def changes(base):
    paths = git("diff", "--name-only", "-z", "--no-renames", base, "HEAD", "--").split("\0")
    return set(filter(None, paths))


def cargo_files():
    # The separate lab pins its path dependency in its own lockfile. Ignore a
    # local, untracked experiment even when it happens to use the same name.
    lab = git("ls-files", "--", "halo/lab/Cargo.lock").splitlines()
    return ["Cargo.toml", "Cargo.lock", *lab]


def checked_files():
    files = {}
    for name in cargo_files():
        path = Path(name)
        if not path.is_file() or path.resolve() != path.absolute():
            raise ValueError(f"Expected a regular file at {name}")
        files[name] = path.read_bytes()
    manifest = files["Cargo.toml"].decode()
    package = tomllib.loads(manifest)["package"]["name"]
    current = version(manifest)
    for name, data in files.items():
        if name.endswith(".lock"):
            entries = tomllib.loads(data.decode()).get("package", [])
            local = [p["version"] for p in entries if p["name"] == package and "source" not in p]
            if local != [number(current)]:
                raise ValueError(f"{package} in {name} must match {number(current)}")
    return files, package, current


def plan(base, current, paths):
    if current < base:
        raise ValueError("The Halo version went backwards. Update from main first.")
    if current == base and any(map(ships, paths)):
        raise ValueError("Product changed. Run python scripts/version.py prepare and commit the Cargo files.")
    full = current > base or any(
        p.startswith((".github/workflows/", ".github/scripts/", "hello-world/",
                      "tests/", "halo/test_", "halo/fixtures/"))
        or p in {"scripts/handoff.py", "scripts/test-msvc.cmd", "scripts/release.py", "scripts/version.py",
                 "scripts/halo_session.py", "scripts/missing_input.py", "hotskillet/explain.py"}
        for p in paths
    )
    return full, current > base


def prepare(base, paths):
    files, package, current = checked_files()
    if current < base:
        raise ValueError("Update the branch from main before choosing a version.")
    if current > base or not any(map(ships, paths)):
        return []
    new = number((*base[:2], base[2] + 1))
    before = f'name = "{package}"\nversion = "{number(current)}"'.encode()
    after = f'name = "{package}"\nversion = "{new}"'.encode()

    def replace(content):
        eol = b"\r\n" if b"\r\n" in content else b"\n"
        pattern = before.replace(b"\n", eol)
        if content.count(pattern) != 1:
            raise ValueError("Expected one matching package in each Cargo file")
        return content.replace(pattern, after.replace(b"\n", eol))

    # Validate all inputs before editing any. Leave other dependency versions alone.
    updated = {name: replace(content) for name, content in files.items()}
    for name, data in updated.items():
        Path(name).write_bytes(data)
    print(f"Prepared Halo {new}")
    return list(updated)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "plan"])
    parser.add_argument("--base", default="origin/main")
    args = parser.parse_args()
    base = git("rev-parse", "--verify", "--end-of-options", args.base + "^{commit}").strip()
    previous = version(git("show", f"{base}:Cargo.toml"))
    paths = changes(base)
    if args.action == "prepare":
        if git("status", "--porcelain", "--", *cargo_files()):
            raise ValueError("Commit your Cargo changes first.")
        prepare(previous, paths)
        return
    _, _, current = checked_files()
    full, release = plan(previous, current, paths)
    # The initial release workflow ships the supervisor's existing manifest version.
    first = not git("ls-tree", "--name-only", base, "--", "scripts/release.py")
    print(f"full={str(full or first).lower()}")
    print(f"publish={str(release or first).lower()}")
    print(f"tag=v{number(current)}")


if __name__ == "__main__":
    try:
        main()
    except ValueError as error:
        raise SystemExit(str(error)) from error
