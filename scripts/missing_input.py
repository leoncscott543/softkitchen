"""Reproduce the Hot Skillet missing-header example with a trusted Halo binary."""

import argparse
import json
import os
from pathlib import Path
from queue import Empty
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

from halo_session import launcher, watching


READER = Path(__file__).resolve().parents[1] / "hotskillet/explain.py"
SOURCE = rb'''#include <stdio.h>
#include "build/answer.h"

int main(void) {
    printf("%d\n", ANSWER);
    return 0;
}
'''


def observe(command, env, project):
    """Record what Halo reports for each run. Only the parent writes the header."""
    header = project / "build/answer.h"
    header.parent.mkdir(parents=True)
    header.write_text("#define ANSWER 2\n")
    (project / "main.c").write_bytes(SOURCE)
    readme = project / "README.md"
    readme.write_text("# Answer\n")

    def launch(n):
        changed, output = [], []
        while (line := lines.get(timeout=30)) is not None:
            if "waiting for edits" in line:
                raise ValueError("Halo could not build the example. Check the C toolchain.")
            if line.startswith(f"halo | r{n}   changed   "):
                changed.append(line.split("   ")[-1])
            if line.isdecimal():
                output.append(line)
            if line.startswith(f"halo | r{n}   exit") and line.endswith("watching"):
                if len(output) != 1:
                    raise ValueError(f"Expected one printed integer during run {n}")
                return {"changed": changed, "stdout": output[0]}
        raise ValueError(f"Halo stopped during run {n}")

    def edit(note):
        draft = project.parent / "draft"
        draft.write_text("# Answer\n" + note + "\n")
        draft.replace(readme)

    with watching(command, project, env=env) as lines:
        initial = launch(1)
        edit("Expect 2.")
        second = launch(2)
        header.write_text("#define ANSWER 10\n")
        try:
            lines.get(timeout=1)
        except Empty:
            pass
        else:
            raise ValueError("Unexpected activity after editing the omitted header")
        edit("I still expect 2.")
        last = launch(3)
    runs = [initial, second, last]
    if runs != [{"changed": [], "stdout": "2"}, {"changed": ["README.md"], "stdout": "2"},
                {"changed": ["README.md"], "stdout": "10"}]:
        raise ValueError("The watch did not reproduce the three expected runs")
    return runs[-1]


def ask(records, *, allow_log=False):
    # Pass only the current grants. Never forward a prior answer or other fields.
    inputs = {name: records[name] for name in ("subject", "launch", "restored")}
    if allow_log:
        inputs["compiler"] = records["compiler"]
    with TemporaryDirectory(prefix="Halo reader ") as empty:
        data = subprocess.check_output([sys.executable, "-I", "-B", READER], cwd=empty,
                                       input=json.dumps(inputs).encode(), timeout=15)
    return json.loads(data)


def collect(binary, root):
    command = launcher(binary)
    clang = shutil.which("clang")
    if not clang and os.name == "nt":
        clang = Path(os.environ["ProgramFiles"]) / "LLVM/bin/clang.exe"
    if not clang or not Path(clang).is_file():
        raise ValueError("Install Clang to run this example")
    env = dict(os.environ, CC=str(clang), LC_ALL="C")
    project = root / "answer"
    launch = observe(command, env, project)
    document = project / "answer.halo"
    history = subprocess.check_output([*command, "--history", document], text=True, timeout=15)
    title, *rows = history.splitlines()
    if [r.split()[:2] for r in rows] != [[str(n), "launched"] for n in (1, 2, 3)]:
        raise ValueError("Expected three launched revisions")
    restored = root / "recovered"
    subprocess.run([*command, "--restore", document, restored, "3"], check=True, timeout=15)
    if sorted(p.name for p in restored.iterdir()) != ["README.md", "main.c"]:
        raise ValueError("Expected only the two recorded files")
    attempt = subprocess.run([*command, "--once", restored], env=env, text=True,
                             capture_output=True, timeout=30)
    if not attempt.returncode:
        raise ValueError("The restored project unexpectedly compiled")
    return {
        "subject": {"project": title.split()[1], "revision": 3, "attempt": 1},
        "launch": launch,
        "restored": {p.name: p.read_text() for p in restored.iterdir()},
        "compiler": attempt.stderr,
    }


def check(binary):
    # Both readers start after the original header and all build files are gone.
    with TemporaryDirectory(prefix="Halo example ") as tmp:
        records = collect(binary, Path(tmp))
    visible = ask(records, allow_log=True)
    limited = ask(records)
    if ("compiler_diagnostic" not in visible or "compiler_diagnostic" in limited
            or limited != {k: v for k, v in visible.items() if k != "compiler_diagnostic"}
            or limited["missing_input"] != "build/answer.h" or limited["original_contents"] is not None):
        raise ValueError("The two answers did not respect the supplied evidence")
    return visible, limited


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="trusted Halo executable")
    parser.add_argument("--with-log", action="store_true", help="show the first reader's answer")
    parser.add_argument("--json", action="store_true", help="emit the selected answer as JSON")
    args = parser.parse_args()
    visible, limited = check(args.binary.resolve(strict=True))
    result = visible if args.with_log else limited
    if args.json:
        print(json.dumps(result, indent=2))
        return
    print(f"Revision {result['subject']['revision']} ran after {result['changed'][0]} changed.")
    print(f'The note said "{result["readme"]}" The program printed {result["observed_output"]}.')
    print(f"{result['include']} includes {result['missing_input']}. "
          f"The copy contains only {' and '.join(result['restored_files'])}.")
    if "compiler_diagnostic" in result:
        print(result["compiler_diagnostic"])
    print("The original header contents are unknown. Recover it or find the step that generates it.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, Empty, subprocess.SubprocessError) as error:
        raise SystemExit(str(error) or "Timed out waiting for Halo") from error
