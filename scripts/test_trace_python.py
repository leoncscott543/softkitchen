"""Exercise the opt-in producer off the project tree with disposable scripts."""

import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


TOOL = Path(__file__).with_name("trace_python.py")


@unittest.skipUnless(
    sys.implementation.name == "cpython" and sys.version_info >= (3, 11),
    "the optional opcode producer needs CPython 3.11+",
)
class Producer(unittest.TestCase):
    def setUp(self):
        files = tempfile.TemporaryDirectory()
        self.addCleanup(files.cleanup)
        self.project = Path(files.name) / "project"
        self.project.mkdir()
        self.source = self.project / "two words.py"
        self.log = self.project.parent / "events"
        self.marker = self.project / "ran"

    def record(self):
        return subprocess.run(
            [sys.executable, "-B", TOOL.resolve(), self.source, self.log],
            capture_output=True,
            text=True,
            cwd=self.project,
            timeout=20,
        )

    def test_bytes_and_return_value(self):
        raw = (
            b"def answer(x):\r\n    return x + 1\r\n"
            b"exec(compile('alien = 7', __file__, 'exec'))\r\n"
            b"print(answer(41))\r\n"
        )
        self.source.write_bytes(raw)
        result = self.record()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "42")
        header, *rows, end = self.log.read_text(encoding="utf-8").splitlines()
        self.assertEqual(header.split("\t")[2:], [self.source.name, hashlib.sha256(raw).hexdigest()])
        self.assertEqual(end, f"end\t{len(rows)}\tok")
        self.assertGreater(len(rows), 3)
        self.assertTrue(any(row.endswith("\tout\treturn\t42") for row in rows))
        self.assertFalse(any("alien" in row for row in rows))
        program = compile(raw, str(self.source), "exec", dont_inherit=True)
        code = {"<module>": program, "answer": program.co_consts[0]}
        for i, row in enumerate(rows, 1):
            seq, line, at, _, pair, name, *_ = row.split("\t")
            self.assertEqual(int(seq), i)
            self.assertIn(int(line), range(1, 5))
            self.assertEqual(pair, code[name].co_code[int(at):int(at) + 2].hex())

    def test_first_call_repeated_visits_and_thread_boundary(self):
        self.source.write_bytes(
            b"from threading import Thread\n"
            b"def increment(previous):\n"
            b"    current = previous + 1\n"
            b"    return current\n"
            b"t = Thread(target=increment, args=(40,))\n"
            b"t.start()\nt.join()\n"
            b"for i in range(3): increment(i)\n"
        )
        result = self.record()
        self.assertEqual(result.returncode, 0, result.stderr)
        _, *rows, end = self.log.read_text(encoding="utf-8").splitlines()
        self.assertEqual(end, f"end\t{len(rows)}\tok")
        values = [r.split("\t")[6:] for r in rows if "\tincrement\t" in r]
        for direction, name, expected in (
            ("in", "previous", [0, 1, 2]), ("in", "constant", [1, 1, 1]),
            ("out", "current", [1, 2, 3]), ("out", "return", [1, 2, 3]),
        ):
            self.assertEqual([int(v[2]) for v in values if v[:2] == [direction, name]], expected)

    def test_rejects_overwrite_or_in_tree_before_execution(self):
        self.source.write_text("open('ran', 'w').close()", encoding="utf-8")
        self.log.write_bytes(b"keep me")
        self.assertNotEqual(self.record().returncode, 0)
        self.assertEqual(self.log.read_bytes(), b"keep me")
        self.log = self.project / "private"
        self.assertNotEqual(self.record().returncode, 0)
        self.assertFalse(self.log.exists())
        self.assertFalse(self.marker.exists())

    def test_exceptions_and_limits_end_the_trace(self):
        self.source.write_bytes(b"raise ValueError('expected')\n")
        self.assertNotEqual(self.record().returncode, 0)
        self.assertTrue(self.log.read_bytes().endswith(b"\tinterrupted\n"))
        self.log = self.log.with_name("limited")
        self.source.write_bytes(b"for n in range(30000): pass\nprint(n)\n")
        result = self.record()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), "29999")
        self.assertTrue(self.log.read_bytes().endswith(b"\tlimit\n"))
        self.assertLessEqual(self.log.stat().st_size, 2 << 20)


if __name__ == "__main__":
    unittest.main()
