"""Test the two evidence views without compiling or fetching anything."""

import json
import subprocess
import sys
import unittest
from unittest.mock import patch

import missing_input


class MissingInputTest(unittest.TestCase):
    def setUp(self):
        self.quote = "main.c:3:10: fatal error: 'out/rate+tax.h' file not found"
        self.records = {
            "subject": {"project": "demo", "revision": 7, "attempt": 2},
            "launch": {"changed": ["notes.md"], "stdout": "13"},
            "restored": {"main.c": '// demo\n#include <stdio.h>\n#include "out/rate+tax.h"\n',
                         "README.md": "# Estimate\nExpect 8.", "notes.md": "Check again."},
            "compiler": self.quote + "\nOther synthetic detail\n",
            "cached_answer": "stale text from an earlier grant",
        }

    def test_only_current_sources_reach_each_reader(self):
        with patch.object(subprocess, "check_output", wraps=subprocess.check_output) as send:
            visible = missing_input.ask(self.records, allow_log=True)
            limited = missing_input.ask(self.records)
        self.assertEqual(send.call_count, 2)
        earlier, later = [json.loads(call.kwargs["input"]) for call in send.call_args_list]
        self.assertEqual(set(earlier), {"subject", "restored", "launch", "compiler"})
        self.assertEqual(set(later), {"subject", "restored", "launch"})
        self.assertEqual(visible.pop("compiler_diagnostic"), self.quote)
        self.assertEqual(visible, limited)
        self.assertEqual(limited, {
            "subject": self.records["subject"], "changed": ["notes.md"], "observed_output": "13",
            "readme": "Expect 8.", "restored_files": ["README.md", "main.c", "notes.md"],
            "include": "main.c:3", "missing_input": "out/rate+tax.h", "original_contents": None,
        })

    def test_unrelated_diagnostics_do_not_support_a_claim(self):
        for quote in (self.quote.replace("main.c", "other.c"), self.quote.replace(":3:", ":8:"),
                      self.quote.replace("rate+tax", "ratetax"), "user text " + self.quote):
            with self.subTest(quote=quote):
                result = missing_input.ask(dict(self.records, compiler=quote), allow_log=True)
                self.assertNotIn("compiler_diagnostic", result)

    def test_refuse_a_present_or_ambiguous_input(self):
        for extra in ({"out/rate+tax.h": "already here"},
                      {"main.c": '#include "first.h"\n#include "second.h"'}):
            with self.subTest(extra=extra):
                records = dict(self.records, restored={**self.records["restored"], **extra})
                result = subprocess.run([sys.executable, "-I", "-B", missing_input.READER],
                                        input=json.dumps(records), text=True, capture_output=True, timeout=15)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")
                self.assertIn("one missing quoted include", result.stderr)


if __name__ == "__main__":
    unittest.main()
