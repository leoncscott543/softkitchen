"""Run one trusted script with a private CPython opcode log for Halo --events.

Only this thread and code compiled from these bytes participate. Opcode events
precede dispatch. The pair at f_lasti comes from public co_code. Specialized and
native instructions remain outside the trace. Recording changes timing.
"""

import dis
import hashlib
import os
from pathlib import Path
import sys
from types import ModuleType


def record(root, log):
    # Identity excludes imports and dynamic code even if the filename matches.
    stack, ours = [root], set()
    while stack:
        code = stack.pop()
        ours.add(id(code))
        stack.extend(x for x in code.co_consts if type(x) is type(code))

    count, pending, closed = 0, None, False

    def finish(reason):
        nonlocal closed
        sys.settrace(None)
        if not closed:
            log.write(f"end\t{count}\t{reason}\n".encode())
            log.flush()
            closed = True

    def emit(row, direction="", name="", value=None):
        nonlocal count
        if type(value) is int and -(1 << 63) <= value < (1 << 63):
            row += f"\t{direction}\t{name}\t{value}"
        raw = f"{count + 1}\t{row}\n".encode()
        if count >= 16_384 or len(raw) > 512 or log.tell() + len(raw) + 32 > 2 << 20:
            finish("limit")
            return
        log.write(raw)
        log.flush()
        count += 1

    def trace(frame, event, arg):
        nonlocal pending
        # A store's local is readable at the next opcode in the same frame.
        if pending:
            owner, row, name = pending
            pending = None
            if owner is frame and name == "return" and event == "return":
                emit(row, "out", name, arg)
            elif owner is frame and name != "return" and event == "opcode":
                emit(row, "out", name, frame.f_locals.get(name))
            else:
                emit(row)
        code = frame.f_code
        if closed or id(code) not in ours:
            return None
        if event == "call":
            frame.f_trace_opcodes, frame.f_trace_lines = True, False
        elif event == "opcode":
            at = frame.f_lasti
            pair = code.co_code[at:at + 2]
            op, slot = dis.opname[pair[0]], pair[1]
            row = f"{frame.f_lineno or 0}\t{at}\t{op}\t{pair.hex()}\t{code.co_qualname}"
            if op in ("RETURN_VALUE", "RETURN_CONST"):
                pending = frame, row, "return"
            elif at >= 2 and code.co_code[at - 2] == dis.EXTENDED_ARG:
                emit(row)  # The low byte alone cannot select a slot.
            elif op in ("LOAD_FAST", "STORE_FAST") or (
                code is root and op in ("LOAD_NAME", "STORE_NAME")
            ):
                # Only the script module has a known dictionary for NAME.
                names = code.co_names if op.endswith("_NAME") else code.co_varnames
                if slot >= len(names):
                    emit(row)
                elif op.startswith("STORE_"):
                    pending = frame, row, names[slot]
                else:
                    emit(row, "in", names[slot], frame.f_locals.get(names[slot]))
            elif op == "LOAD_CONST" and slot < len(code.co_consts):
                emit(row, "in", "constant", code.co_consts[slot])
            else:
                emit(row)
        return trace

    main = ModuleType("__main__")
    main.__file__ = root.co_filename
    sys.modules["__main__"] = main
    sys.argv, sys.path[0] = [main.__file__], str(Path(main.__file__).parent)
    sys._getframe().f_trace_opcodes = True  # Enable opcode events on CPython 3.12.
    sys.settrace(trace)
    try:
        exec(root, vars(main))
    except BaseException:
        finish("interrupted")
        raise
    finish("ok" if sys.gettrace() is trace and count and not pending else "interrupted")


def demo():
    """Start the bundled example and its reader, then discard the private log."""
    import subprocess
    import tempfile
    import time

    root = Path(__file__).resolve().parents[1]
    project = root / "halo" / "fixtures" / "counter"
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target"))
    binary = "halo.exe" if os.name == "nt" else "halo"
    halo = target / "release" / binary
    if not halo.is_file():
        sys.exit("Build the reader first with cargo build --locked --release --bin halo")
    if not sys.stdout.isatty() or not sys.stdin.isatty():
        sys.exit("Use --demo in a terminal")
    with tempfile.TemporaryDirectory(prefix="halo-counter-") as folder:
        log = Path(folder) / "events"
        with subprocess.Popen(
            [sys.executable, "-B", Path(__file__).resolve(), project / "main.py", log],
            cwd=project,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        ) as child:
            try:
                deadline = time.monotonic() + 5
                while not log.exists():
                    if child.poll() is not None or time.monotonic() > deadline:
                        sys.exit("The sample did not start recording")
                    time.sleep(0.01)
                result = subprocess.run(
                    [halo, "--core", "--events", log, "--goto", "main.py:5", project]
                )
                return result.returncode or child.poll() or 0
            finally:
                if child.poll() is None:
                    child.terminate()


if __name__ == "__main__":
    if sys.argv[1:] == ["--demo"]:
        sys.exit(demo())
    if len(sys.argv) != 3 or sys.implementation.name != "cpython" or sys.version_info < (3, 11):
        sys.exit("Use CPython 3.11+ with trace_python.py TRUSTED_SCRIPT NEW_PRIVATE_LOG or --demo")
    source, path = Path(sys.argv[1]).resolve(), Path(sys.argv[2])
    if not source.is_file() or source.parent in path.resolve().parents:
        sys.exit("Choose a script and a new log outside its directory")
    with source.open("rb") as src:
        raw = src.read((1 << 20) + 1)
    if len(raw) > 1 << 20 or any(ord(c) < 32 or c == "\\" for c in source.name):
        sys.exit("Use a regular script up to 1 MiB with a simple filename")
    program = compile(raw, str(source), "exec", dont_inherit=True)
    header = f"CPY1\t{sys.version.split()[0]}\t{source.name}\t{hashlib.sha256(raw).hexdigest()}\n"
    try:
        log = open(path, "xb", opener=lambda p, flags: os.open(p, flags, 0o600))
    except FileExistsError:
        sys.exit("That log already exists. Choose a new file for this run.")
    with log as output:
        output.write(header.encode())
        output.flush()
        record(program, output)
