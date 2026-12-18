"""Check a portable project on two hosts using a fresh, synthetic history."""

import argparse
import hashlib
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
import threading


SOURCES = (b'print("first")\n', b'print(\n', b'print("repaired")\n')
PRIVATE = b"KITCHEN_SYNTHETIC_DO_NOT_CAPTURE"
NAME = "sample.halo"


def run(command, *args):
    return subprocess.check_output([*command, *args], text=True, timeout=30)


def capture(command, root):
    project = root / "sample"
    project.mkdir()
    (project / ".env").write_bytes(PRIVATE)
    attachments = project / ".codex-attachments"
    attachments.mkdir()
    (attachments / "note.md").write_bytes(PRIVATE)
    source = project / "main.py"
    source.write_bytes(SOURCES[0])
    lines = Queue()

    def read(stream):
        for line in stream:
            lines.put(line)
        lines.put(None)

    def until(marker):
        while line := lines.get(timeout=30):
            if marker in line:
                return
        raise RuntimeError(f"Watch exited before {marker!r}")

    with subprocess.Popen([*command, project], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT, text=True) as session:
        reader = threading.Thread(target=read, args=(session.stdout,), daemon=True)
        reader.start()
        try:
            until("first")
            until("   watching")
            source.write_bytes(SOURCES[1])
            until("build failed")
            source.write_bytes(SOURCES[2])
            until("repaired")
            until("   watching")
        finally:
            if session.poll() is None:
                session.stdin.write("\n")
                session.stdin.flush()
                try:
                    session.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    session.kill()
                    raise
            reader.join(timeout=5)
        if session.returncode or reader.is_alive():
            raise RuntimeError("Watch or its child did not exit cleanly")
    return project / NAME


def history(command, document):
    text = run(command, "--history", document)
    rows = text.splitlines()
    if len(rows) != 4 or [line.split()[:2] for line in rows[1:]] != [
            ["1", "launched"], ["2", "failed"], ["3", "launched"]]:
        raise ValueError("Expected a working revision, a failed edit and a repair")
    return text.encode()


def checksum(command, data, log):
    # Include the exact launcher, the document and the normalized history.
    with command[-1].open("rb") as binary:
        result = hashlib.file_digest(binary, "sha256")
    result.update(data)
    result.update(log)
    return result.hexdigest()


def save(command, folder, root):
    document = capture(command, root)
    log = history(command, document)
    data = document.read_bytes()
    if PRIVATE in data:
        raise ValueError("The synthetic private marker reached the document")
    folder.mkdir()
    (folder / NAME).write_bytes(data)
    (folder / "fingerprint").write_text(checksum(command, data, log), encoding="ascii")


def verify(command, folder, root):
    data = (folder / NAME).read_bytes()
    document = root / NAME
    document.write_bytes(data)
    log = history(command, document)
    if checksum(command, data, log) != (folder / "fingerprint").read_text(encoding="ascii"):
        raise ValueError("The executable, document or history changed between hosts")
    for n, source in enumerate(SOURCES, 1):
        dest = root / f"revision-{n}"
        run(command, "--restore", document, dest, str(n))
        main = dest / "main.py"
        if list(dest.iterdir()) != [main] or main.is_symlink() or main.read_bytes() != source:
            raise ValueError(f"Unexpected restored files in revision {n}")
        expected = {1: "first", 3: "repaired"}.get(n)
        if expected and run(command, "--once", dest).strip() != expected:
            raise ValueError(f"Wrong program output for revision {n}")
    damaged = root / "broken.halo"
    damaged.write_bytes(data[:12])
    dest = root / "refused"
    attempt = subprocess.run([*command, "--restore", damaged, dest], timeout=10,
                             capture_output=True, text=True)
    if (attempt.returncode == 0 or "incomplete .halo" not in attempt.stderr
            or dest.exists() or damaged.read_bytes() != data[:12]):
        raise ValueError("A short copy should be rejected unchanged, without creating a project")
    print("Restored all three revisions, ran both valid programs and rejected the damaged copy.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["save", "verify"])
    parser.add_argument("binary", type=Path)
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    with binary.open("rb") as stream:
        portable = stream.read(4) == b"MZqF"
    command = ["sh", binary] if portable and os.name != "nt" else [binary]
    with tempfile.TemporaryDirectory(prefix="halo handoff ") as scratch:
        action = save if args.action == "save" else verify
        action(command, args.folder, Path(scratch))


if __name__ == "__main__":
    main()
