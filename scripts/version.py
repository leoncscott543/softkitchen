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
    if path.startswith("halo/lab/"):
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


def plan(base, current, paths):
    if current < base:
        raise ValueError("The Halo version went backwards. Update from main first.")
    if current == base and any(map(ships, paths)):
        raise ValueError("Product changed. Run python scripts/version.py prepare and commit both Cargo files.")
    full = current > base or any(p.startswith((".github/workflows/", "hello-world/", "halo/test_"))
                                 or p in {"scripts/release.py", "scripts/version.py"} for p in paths)
    return full, current > base


def prepare(base, paths):
    manifest = Path("Cargo.toml")
    lockfile = Path("Cargo.lock")
    old = manifest.read_bytes()
    lock = lockfile.read_bytes()
    current = version(old.decode())
    if current < base:
        raise ValueError("Update the branch from main before choosing a version.")
    if current > base or not any(map(ships, paths)):
        return False
    new = number((*base[:2], base[2] + 1))
    package = tomllib.loads(old.decode())["package"]["name"]
    before = f'name = "{package}"\nversion = "{number(current)}"'.encode()
    after = f'name = "{package}"\nversion = "{new}"'.encode()

    def replace(content):
        eol = b"\r\n" if b"\r\n" in content else b"\n"
        pattern = before.replace(b"\n", eol)
        if content.count(pattern) != 1:
            raise ValueError("Expected one matching package in each Cargo file")
        return content.replace(pattern, after.replace(b"\n", eol))

    # Validate both inputs before editing either. Leave dependency versions alone.
    updated, updated_lock = replace(old), replace(lock)
    manifest.write_bytes(updated)
    lockfile.write_bytes(updated_lock)
    print(f"Prepared Halo {new}")
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "plan"])
    parser.add_argument("--base", default="origin/main")
    args = parser.parse_args()
    base = git("rev-parse", "--verify", "--end-of-options", args.base + "^{commit}").strip()
    previous = version(git("show", f"{base}:Cargo.toml"))
    paths = changes(base)
    if args.action == "prepare":
        if git("status", "--porcelain", "--", "Cargo.toml", "Cargo.lock"):
            raise ValueError("Commit your Cargo changes first.")
        prepare(previous, paths)
        return
    current = version(Path("Cargo.toml").read_text(encoding="utf-8"))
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
