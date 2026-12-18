"""Drive the built Halo executable in isolated, disposable project directories."""

import json
import os
from pathlib import Path
from queue import Empty, Queue
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
HALO = Path(sys.argv.pop(1)).resolve() if __name__ == "__main__" and len(sys.argv) > 1 else (
    ROOT / "target/release" / ("halo.exe" if os.name == "nt" else "halo")
)
ALL = os.environ.get("HALO_REQUIRE_LANGUAGES") == "1"

# POSIX subprocess has no interactive shell to dispatch an APE file.
with HALO.open("rb") as binary:
    LAUNCH = ["sh"] if os.name == "posix" and binary.read(4) == b"MZqF" else []


class TerminalTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="halo terminal ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "a project"
        self.project.mkdir()
        self.record = self.project / "a project.halo"
        self.env = dict(os.environ, CARGO_INCREMENTAL="0", GOWORK="off")
        # Keep the child project's target and scratch files out of our build.
        self.env.pop("CARGO_TARGET_DIR", None)

    def run_cli(self, *args, **options):
        return subprocess.run([*LAUNCH, HALO, *args], cwd=self.root, env=self.env, text=True,
                              capture_output=True, timeout=120, **options)

    def test_help_directory_and_error_paths(self):
        self.assertIn("--once", self.run_cli("--help").stdout)
        self.assertTrue(self.run_cli("-V").stdout.startswith("halo "))
        for extra in (["--once", "absent"], ["--exec"], ["--unknown"], ["--once", self.project]):
            self.assertNotEqual(self.run_cli(*extra).returncode, 0)
        (self.project / "main.py").touch()
        (self.project / "main.c").touch()
        ambiguous = self.run_cli("--once", self.project)
        self.assertNotEqual(ambiguous.returncode, 0)
        self.assertIn("--exec", ambiguous.stderr)

    def test_existing_hello_world(self):
        case = self.run_cli("--once", ROOT / "hello-world")
        self.assertEqual(case.returncode, 0, case.stderr)
        self.assertEqual(case.stdout, "Hello World ! 1+ 1 = 2\n")

    def test_core_inspects_source_without_running_it(self):
        marker = self.root / "ran"
        source = self.project / "main.py"
        source.write_text(f"from pathlib import Path\nPath({str(marker)!r}).touch()\n", encoding="utf-8")
        private = self.project / ".env.local"
        private.write_bytes(b"HALO_EXCLUDED_TEST_VALUE")
        attachments = self.project / ".codex-attachments"
        attachments.mkdir()
        (attachments / "note.md").write_bytes(b"HALO_ATTACHMENT_TEST_VALUE")
        guide = self.project / ".codex-attachments-guide.md"
        guide.write_bytes(b"public")
        args = ("--core", "--once", self.project)
        observed = self.run_cli(*args, "--query", "kind=file head", encoding="utf-8")
        self.assertEqual(observed.returncode, 0, observed.stderr)
        self.assertIn("main.py", observed.stdout)
        self.assertIn("2 excluded", observed.stdout)
        self.assertIn(guide.name, observed.stdout)
        self.assertNotIn("note.md", observed.stdout + observed.stderr)
        self.assertNotIn(".env.local", observed.stdout)
        self.assertNotIn("HALO_EXCLUDED_TEST_VALUE", observed.stdout + observed.stderr)
        refused = self.run_cli(*args, "--exec", sys.executable, source, encoding="utf-8")
        self.assertEqual(refused.returncode, 2, refused.stderr)
        self.assertFalse(marker.exists())
        self.assertEqual(set(self.project.iterdir()), {source, private, attachments, guide})

    def start_mcp(self, *args):
        self.start_watch("--mcp", *args)
        request_id = 0

        def request(method, **params):
            nonlocal request_id
            request_id += 1
            params["_meta"] = {"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                               "io.modelcontextprotocol/clientCapabilities": {}}
            message = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params}
            self.halo.stdin.write(json.dumps(message) + "\n")
            self.halo.stdin.flush()
            response = json.loads(self.until(""))
            self.assertEqual(response["id"], request_id)
            self.assertEqual(response["result"]["resultType"], "complete")
            return response["result"]

        def tool(name, *, error=False, **arguments):
            result = request("tools/call", name=name, arguments=arguments)
            self.assertEqual(result["isError"], error, result)
            if not error:
                self.assertEqual(result["structuredContent"], json.loads(result["content"][0]["text"]))
                return result["structuredContent"]

        discovery = request("server/discover")
        self.assertIn("2026-07-28", discovery["supportedVersions"])
        listing = request("tools/list")
        for result in (discovery, listing):
            self.assertEqual(result["ttlMs"], 0)
            self.assertEqual(result["cacheScope"], "private")
        tools = listing["tools"]
        self.assertEqual([t["name"] for t in tools], ["halo_query", "halo_read"])
        self.assertTrue(all(t["annotations"]["readOnlyHint"] for t in tools))
        return tool

    def test_core_mcp_reopens_the_same_evidence_in_another_process(self):
        source = self.project / "main.c"
        source.write_bytes(b"1+1")
        image = self.root / "dinner.core.halo"
        save = self.run_cli("--core", "--once", "--save", image, self.project)
        self.assertEqual(save.returncode, 0, save.stderr)
        tool = self.start_mcp("--open", image)
        old = tool("halo_read", path="main.c")
        self.assertEqual(old["data"], {"text": "1+1"})
        self.stop_watch()
        source.write_bytes(b"9+1")
        tool = self.start_mcp("--open", image)
        row = tool("halo_query", select={"history": "main.c"}, at=old["at"])["records"]
        self.assertEqual(row, [old["record"]])
        self.assertEqual(tool("halo_read", id=row[0]["id"], at=old["at"]), old)
        self.stop_watch()
        image.write_bytes(image.read_bytes()[:-1])
        for args in [("--open", image), ("--open", image, "--build"), ("--once", self.project),
                     ("--plain", self.project), (self.project, "--exec", "refuse"), ()]:
            bad = self.run_cli("--mcp", *args, input="")
            self.assertNotEqual(bad.returncode, 0)
            self.assertEqual(bad.stdout, "")

    def test_core_mcp_keeps_the_same_moment_across_an_edit(self):
        source = self.project / "main.c"
        source.write_bytes(b"1+1")
        (self.project / ".env.local").write_bytes(b"excluded")
        (self.project / "empty").touch()
        (self.project / "binary").write_bytes(b"\xff\x00\x02")
        tool = self.start_mcp(self.project)
        first = tool("halo_query", select="state", limit=1)
        at = first["at"]
        original = tool("halo_read", path="main.c", at=at)
        old = original["record"]["id"]
        self.assertEqual(original["data"], {"text": "1+1"})
        ready = self.root / "new.c"
        ready.write_bytes(b"9+1")
        ready.replace(source)
        deadline = time.monotonic() + 15
        while True:
            current = tool("halo_read", path="main.c")
            if current["data"] == {"text": "9+1"}:
                break
            self.assertLess(time.monotonic(), deadline, current)
            time.sleep(0.02)
        new = current["record"]["id"]
        self.assertNotEqual(old, new)
        self.assertEqual(tool("halo_read", path="main.c", at=at), original)
        self.assertEqual(tool("halo_read", id=old, offset=1, limit=1)["data"], {"text": "+"})
        self.assertEqual(tool("halo_read", path="empty")["data"], {"text": ""})
        self.assertEqual(tool("halo_read", path="binary")["data"], {"hex": "ff0002"})
        self.assertIsNone(tool("halo_read", path=".")["data"])
        rest = tool("halo_query", select="state", at=at, before=first["next"])
        rows = first["records"] + rest["records"]
        self.assertEqual({r["name"] for r in rows}, {".", "main.c", "empty", "binary"})
        self.assertEqual([r["id"] for r in rows if r["name"] == "main.c"], [old])
        self.assertEqual(tool("halo_query", select={"to": old}, at=at)["records"], [])
        claim, = tool("halo_query", select={"to": old})["records"]
        self.assertEqual(claim["link"]["relation"], "revision")
        self.assertIn(claim, tool("halo_query", select={"from": new})["records"])
        self.assertIn(claim, tool("halo_query", select={"since": at})["records"])
        tool("halo_read", id=new, at=at, error=True)
        tool("halo_read", path=".env.local", error=True)
        tool("halo_read", path="../outside", error=True)
        tool("halo_query", select={"kind": "fiction"}, error=True)
        self.assertEqual(tool("halo_read", id=old)["data"], original["data"])
        self.stop_watch()
        self.assertFalse(self.record.exists())

    def test_readme_prints_or_creates_without_overwriting(self):
        manual = self.run_cli("--readme", encoding="utf-8")
        self.assertEqual(manual.returncode, 0, manual.stderr)
        self.assertTrue(manual.stdout.startswith("# Halo"))
        path = self.root / "my instructions.md"
        write = self.run_cli("--readme", path)
        self.assertEqual(write.returncode, 0, write.stderr)
        self.assertEqual(path.read_text(encoding="utf-8"), manual.stdout)
        path.write_text("keep my changes")
        self.assertNotEqual(self.run_cli("--readme", path).returncode, 0)
        self.assertEqual(path.read_text(), "keep my changes")

    def test_explicit_command_preserves_arguments_stdin_and_status(self):
        case = self.run_cli("--once", self.project, "--exec", sys.executable, "-c",
                            "import sys; print(sys.argv[1], input()); sys.exit(17)",
                            "two words & more", input="abc\n")
        self.assertEqual(case.returncode, 17, case.stderr)
        self.assertEqual(case.stdout, "two words & more abc\n")
        if os.name == "nt":
            wide = self.run_cli("--once", self.project, "--exec", sys.executable, "-c",
                                "import sys; sys.exit(256)")
            self.assertEqual(wide.returncode, 1, wide.stderr)

    def test_detected_languages(self):
        cases = [
            ("C++", "main.cpp", '#include <cstdio>\nint main(){ puts("done"); }', None),
            ("Rust", "main.rs", 'fn main(){println!("done");}', "rustc"),
            ("Cargo", "src/main.rs", 'fn main(){println!("done");}', "cargo"),
            ("Python", "main.py", 'print("done")', "python" if os.name == "nt" else "python3"),
            ("Node.js", "index.js", 'console.log("done")', "node"),
            ("Go", "main.go", 'package main\nimport "fmt"\nfunc main(){fmt.Println("done")}', "go"),
            ("Java", "Main.java", 'class Main { public static void main(String[] args)'
                                   '{System.out.println("done");} }', "javac"),
        ]
        for name, entry, content, tool in cases:
            with self.subTest(name=name):
                if tool and not shutil.which(tool) and not ALL:
                    self.skipTest(f"{tool} unavailable")
                directory = self.project / name
                path = directory / entry
                path.parent.mkdir(parents=True)
                path.write_text(content)
                if name == "Cargo":
                    (directory / "Cargo.toml").write_text(
                        '[package]\nname="check_halo"\nversion="0.1.0"\nedition="2021"\n')
                if name == "Go":
                    (directory / "go.mod").write_text("module example.org/demo\n\ngo 1.20\n")
                result = self.run_cli("--once", directory)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, "done\n")

    def start_watch(self, *args):
        self.lines = Queue()
        self.log = []
        self.halo = subprocess.Popen([*LAUNCH, HALO, *args], cwd=self.root, env=self.env, text=True,
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.STDOUT)
        self.addCleanup(self.stop_watch)
        def capture():
            for line in self.halo.stdout:
                self.lines.put(line.rstrip())

        self.reader = threading.Thread(target=capture, daemon=True)
        self.reader.start()
        if not args:
            self.halo.stdin.write(f'"{self.project}"\n')
            self.halo.stdin.flush()

    def until(self, message, timeout=30):
        limit = time.monotonic() + timeout
        while time.monotonic() < limit:
            try:
                line = self.lines.get(timeout=0.1)
            except Empty:
                if self.halo.poll() is not None:
                    break
                continue
            self.log.append(line)
            if message in line:
                return line
        self.fail(f"Did not receive {message!r}. Output {self.log[-20:]}")

    def stop_watch(self):
        if self.halo.stdin.closed:
            return
        try:
            if self.halo.poll() is None:
                if "--mcp" in self.halo.args:
                    self.halo.stdin.close()
                else:
                    self.halo.stdin.write("\n")
                    self.halo.stdin.flush()
                self.halo.wait(timeout=10)
            self.assertEqual(self.halo.returncode, 0, self.log[-12:])
        finally:
            if self.halo.poll() is None:
                self.halo.kill()
                self.halo.wait(timeout=5)
            self.halo.stdin.close()
            self.reader.join(timeout=3)
            self.assertFalse(self.reader.is_alive(), "A child kept the output stream open")
            self.halo.stdout.close()

    def stage_inside_project(self):
        # Some development shells put temporary build outputs in the workspace.
        self.env.update(TMPDIR=str(self.project), TEMP=str(self.project), TMP=str(self.project))

    def test_watch_rebuild_after_one_shot_product_exits(self):
        # Halo's own executable must never invalidate the pending revision.
        self.stage_inside_project()
        source = self.project / "main.c"
        before = b'#include <stdio.h>\nint main(void) { puts("before"); }'
        broken = b"#error broken_edit\n"
        after = b'#include <stdio.h>\nint main(void) { puts("recovered"); }'
        source.write_bytes(before)
        self.start_watch()
        self.until("before")
        self.until("   watching")
        self.assertTrue(self.record.is_file())
        # The record's own updates must not schedule another build.
        self.record.touch()
        time.sleep(1)
        source.write_bytes(broken)
        self.until("build failed")
        source.write_bytes(after)
        self.until("recovered")
        self.until("   watching")
        self.stop_watch()
        self.assertCountEqual(self.project.iterdir(), [source, self.record])
        self.assertEqual(sum("   preparing " in line for line in self.log), 3, self.log)
        history = self.run_cli("--history", self.record)
        self.assertEqual(history.returncode, 0, history.stderr)
        header, *entries = history.stdout.splitlines()
        self.assertRegex(header, r"^Project [0-9a-f]{32}$")
        self.assertEqual([line.split()[:2] for line in entries],
                         [["1", "launched"], ["2", "failed"], ["3", "launched"]])

        for revision, expected in [(1, before), (2, broken), (3, after)]:
            out = self.root / f"revision {revision}"
            restore = self.run_cli("--restore", self.record, out, str(revision))
            self.assertEqual(restore.returncode, 0, restore.stderr)
            self.assertEqual((out / "main.c").read_bytes(), expected)
        out = self.root / "latest"
        latest = self.run_cli("--restore", self.record, out)
        self.assertEqual(latest.returncode, 0, latest.stderr)
        self.assertEqual((out / "main.c").read_bytes(), after)
        self.assertNotEqual(self.run_cli("--restore", self.record, out, "1").returncode, 0)
        self.assertEqual((out / "main.c").read_bytes(), after)

    def test_capture_starts_only_after_the_first_successful_launch(self):
        source = self.project / "main.c"
        source.write_text("#error first_attempt\n")
        self.start_watch()
        self.until("build failed")
        self.assertFalse(self.record.exists())
        source.write_text('#include <stdio.h>\nint main(void) { puts("fixed"); }')
        self.until("fixed")
        self.until("   watching")
        self.assertTrue(self.record.is_file())

    def test_once_and_custom_watch_do_not_capture(self):
        (self.project / "main.py").write_text('print("plain")')
        once = self.run_cli("--once", self.project)
        self.assertEqual(once.returncode, 0, once.stderr)
        self.assertFalse(self.record.exists())
        self.start_watch(self.project, "--exec", sys.executable, "-c", 'print("custom task")')
        self.until("custom task")
        self.until("   watching")
        self.stop_watch()
        self.assertFalse(self.record.exists())

    def test_open_in_place_and_restore_from_a_single_file(self):
        source = self.project / "main.py"
        source.write_text('print("portable")')
        (self.project / ".env").write_text("private configuration")
        attachment = self.project / "nested" / ".CoDeX-AtTaChMeNtS" / "note.md"
        attachment.parent.mkdir(parents=True)
        attachment.write_bytes(b"HALO_ATTACHMENT_TEST_VALUE")
        if os.name == "posix":
            (self.project / "link.txt").symlink_to(".env")
        self.start_watch()
        self.until("portable")
        self.until("   watching")
        self.stop_watch()
        original = self.record.read_bytes()
        self.assertNotIn(b"private configuration", original)
        self.assertFalse(attachment.read_bytes() in original, "attachment bytes entered history")
        moved = self.root / "another computer" / self.record.name
        moved.parent.mkdir()
        shutil.copyfile(self.record, moved)
        for path in [self.record, moved]:
            result = self.run_cli("--once", path)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, "portable\n")
            self.assertEqual(path.read_bytes(), original)
        self.assertCountEqual(moved.parent.iterdir(), [moved, moved.parent / "main.py"])
        self.assertEqual((moved.parent / "main.py").read_bytes(), source.read_bytes())

        # A person may keep the only two downloads together, then open one
        # with the other. Leave the app in place and restore just the source.
        together = self.root / "two files"
        together.mkdir()
        app = together / HALO.name
        document = together / self.record.name
        shutil.copy2(HALO, app)
        shutil.copyfile(self.record, document)
        result = subprocess.run([*LAUNCH, app, "--once", document], cwd=self.root, env=self.env,
                                capture_output=True, text=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "portable\n")
        self.assertCountEqual(together.iterdir(), [app, document, together / "main.py"])

    def test_corrupt_record_never_runs_the_adjacent_project(self):
        source = self.project / "main.py"
        code = 'from pathlib import Path\nPath("ran").touch()\n'
        source.write_text(code)
        damaged = b"unrecognized or truncated data"
        self.record.write_bytes(damaged)
        result = self.run_cli("--once", self.record)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.project / "ran").exists())
        self.assertEqual(self.record.read_bytes(), damaged)
        self.assertEqual(source.read_text(), code)

    def start_live_product(self):
        # A new process can reuse the previous PID.
        (self.project / "main.py").write_text(
            "import os, time\n"
            "token = os.urandom(8).hex()\n"
            "while True:\n"
            "    print('alive', os.getpid(), token, flush=True)\n"
            "    time.sleep(.1)\n"
        )
        self.start_watch()
        return self.until("alive ")

    def test_failed_check_keeps_live_product_and_accepts_next_save(self):
        first = self.start_live_product()
        source = self.project / "main.py"
        source.write_text("print(\n")
        self.until("build failed")
        self.assertEqual(first, self.until("alive "))
        source.write_text('print("replacement",flush=True)')
        self.until("replacement")
        self.until("   watching")

    def test_ambiguous_edit_releases_only_the_rejected_stage(self):
        self.stage_inside_project()
        first = self.start_live_product()
        # Match the pid-revision-timestamp directories owned by the supervisor.
        original = set(self.project.glob(".halo-stage-*-*-*"))
        self.assertEqual(len(original), 1)

        conflict = self.project / "main.c"
        conflict.touch()
        self.until("Multiple entry points")
        self.assertEqual(first, self.until("alive "))
        self.assertEqual(set(self.project.glob(".halo-stage-*-*-*")), original)

        conflict.unlink()
        self.until("r3   running")
        self.assertNotEqual(first, self.until("alive "))
        current = set(self.project.glob(".halo-stage-*-*-*"))
        self.assertEqual(len(current), 1)
        self.assertTrue(original.isdisjoint(current))

    def test_enter_stops_a_foreground_task_and_its_child(self):
        # The grandchild inherits the output pipe. stop_watch() can observe
        # EOF only once both generations have released their handles.
        (self.project / "main.py").write_text(
            "import subprocess, sys\n"
            "subprocess.run([sys.executable, '-c', "
            "\"import time; print('child ready', flush=True); time.sleep(15)\"])\n"
        )
        self.start_watch()
        self.until("child ready")
        # Exercise the newline and bounded EOF check in the registered cleanup.


if __name__ == "__main__":
    unittest.main()
