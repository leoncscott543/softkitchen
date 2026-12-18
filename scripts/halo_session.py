"""Run the selected native or portable Halo in a disposable CI project."""

from contextlib import contextmanager
import os
from queue import Queue
import subprocess
from threading import Thread


def launcher(binary):
    with binary.open("rb") as app:
        shell = ["sh"] if os.name == "posix" and app.read(4) == b"MZqF" else []
    return [*shell, binary]


@contextmanager
def watching(command, project, *, env=None):
    lines = Queue()

    def capture(stream):
        for line in stream:
            lines.put(line.rstrip("\r\n"))
        lines.put(None)

    with subprocess.Popen([*command, project], env=env, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                          text=True, encoding="utf-8", errors="replace") as session:
        reader = Thread(target=capture, args=(session.stdout,), daemon=True)
        reader.start()
        try:
            yield lines
        finally:
            if session.poll() is None:
                try:
                    session.stdin.write("\n")
                    session.stdin.flush()
                except BrokenPipeError:
                    pass
                try:
                    session.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    session.kill()
                    raise
            reader.join(timeout=5)
        if session.returncode or reader.is_alive():
            raise RuntimeError("Watch or its child did not exit cleanly")
