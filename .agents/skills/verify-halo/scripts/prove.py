#!/usr/bin/env python3
"""Drive a trusted Halo executable through the existing terminal tests."""

import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[4]
FEATURES = {
    "core": ("core_inspects_source_without_running_it",
             "core_mcp_keeps_the_same_moment_across_an_edit",
             "core_mcp_reopens_the_same_evidence_in_another_process"),
    "launch": ("existing_hello_world", "explicit_command_preserves_arguments_stdin_and_status",
               "once_and_custom_watch_do_not_capture"),
    "watch": ("failed_check_keeps_live_product_and_accepts_next_save",
              "ambiguous_edit_releases_only_the_rejected_stage",
              "enter_stops_a_foreground_task_and_its_child"),
    "history": ("capture_starts_only_after_the_first_successful_launch",
                "open_in_place_and_restore_from_a_single_file",
                "corrupt_record_never_runs_the_adjacent_project"),
}


def digest(binary):
    with binary.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("feature", choices=["doctor", "all", *FEATURES], default="all", nargs="?")
    parser.add_argument("--binary", type=Path, help="use this trusted download or native executable")
    args = parser.parse_args()
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    native = target / "release" / ("halo.exe" if os.name == "nt" else "halo")
    binary = (args.binary or native).resolve(strict=True)
    with binary.open("rb") as stream:
        shell = ["sh"] if os.name == "posix" and stream.read(4) == b"MZqF" else []
    sha = digest(binary)
    version = subprocess.check_output([*shell, binary, "--version"], timeout=15, text=True).strip()
    expected = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    if version != f"halo {expected}":
        raise SystemExit(f"Expected halo {expected} in this checkout. Got {version!r}.")
    print(version, sha, flush=True)
    if args.feature == "doctor":
        return

    groups = FEATURES if args.feature == "all" else [args.feature]
    cases = ["TerminalTest.test_" + case for group in groups for case in FEATURES[group]]
    cmd = [sys.executable, "-B", "halo/test_cli.py", binary, "-v", *cases]
    result = subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    sys.stdout.buffer.write(result.stdout)
    if result.returncode or b"skipped" in result.stdout or digest(binary) != sha:
        raise SystemExit("Incomplete verification. Check failures, skips and any change to the binary.")

    # Retain a small receipt without personal paths, process output or source.
    directory = ROOT / "target" / "evidence"
    directory.mkdir(parents=True, exist_ok=True)
    proof = {"checked_utc": datetime.now(timezone.utc).isoformat(),
             "host": [platform.system(), platform.machine()], "version": version,
             "sha256": sha, "passed": cases}
    with tempfile.NamedTemporaryFile(mode="w", dir=directory, prefix="halo-", suffix=".json",
                                     delete=False, encoding="utf-8") as out:
        json.dump(proof, out, indent=2)
        out.write("\n")
    print(Path(out.name).relative_to(ROOT))


if __name__ == "__main__":
    main()
