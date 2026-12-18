"""Keep Kitchen's project skills usable in ordinary and recursive checkouts."""

import ast
import json
from pathlib import Path
import runpy
import subprocess
import sys
import unittest


ROOT = Path(__file__).resolve().parent.parent
SKILLS = ROOT / ".agents/skills"
LIBRARY = ROOT / "third_party/open-factory"
PIN = "0b44aaf311e15a24b6a19bd5449ff7b6579e155e"


class SkillTest(unittest.TestCase):
    def test_verifier_starts_on_unix_and_rejects_the_wrong_program(self):
        proof = SKILLS / "verify-halo/scripts/prove.py"
        self.assertTrue(proof.read_bytes().startswith(b"#!/usr/bin/env python3\n"))
        result = subprocess.run([sys.executable, "-B", proof, "doctor", "--binary", sys.executable],
                                capture_output=True, text=True, timeout=20)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Expected halo ", result.stderr)

    def test_delivery_guides_and_terminal_cases(self):
        for name in ("poteto-mode", "verify-halo", "kitchen-delivery"):
            text = (SKILLS / name / "SKILL.md").read_text(encoding="utf-8")
            self.assertTrue(text.startswith(f"---\nname: {name}\ndescription: "))
        skill = SKILLS / "verify-halo"
        groups = runpy.run_path(str(skill / "scripts/prove.py"))["FEATURES"]
        harness = ast.parse((ROOT / "halo/test_cli.py").read_text(encoding="utf-8"))
        suite = next(n for n in harness.body if isinstance(n, ast.ClassDef) and n.name == "TerminalTest")
        methods = {n.name for n in suite.body if isinstance(n, ast.FunctionDef)}
        self.assertEqual(set(groups), {"core", "launch", "watch", "history"})
        for group, cases in groups.items():
            self.assertTrue((skill / "features" / f"{group}.md").is_file())
            self.assertTrue(cases)
            for case in cases:
                self.assertIn("test_" + case, methods)

    def test_catalog_points_at_the_pinned_local_plugin(self):
        manifest = ROOT / ".agents/plugins/marketplace.json"
        catalog = json.loads(manifest.read_text(encoding="utf-8"))
        entry, = catalog["plugins"]
        self.assertEqual(entry["name"], "pstack")
        self.assertEqual(entry["source"], {"source": "local",
                         "path": "./third_party/open-factory/plugins/pstack"})
        self.assertEqual(entry["policy"]["installation"], "AVAILABLE")
        self.assertIn("url = https://github.com/itsmekeyan/open-factory.git",
                      (ROOT / ".gitmodules").read_text(encoding="utf-8"))
        self.assertIn(PIN, (ROOT / "third_party/README.md").read_text(encoding="utf-8"))
        if (ROOT / ".git").exists():
            ref = subprocess.check_output(["git", "ls-files", "-s", "--", "third_party/open-factory"],
                                          cwd=ROOT, text=True)
            self.assertEqual(ref.split()[:2], ["160000", PIN])
        # Building Halo never has to download or execute third-party tools.
        if not LIBRARY.exists() or not any(LIBRARY.iterdir()):
            return
        plugin = ROOT / entry["source"]["path"]
        info = json.loads((plugin / ".codex-plugin/plugin.json").read_text(encoding="utf-8"))
        self.assertEqual((info["name"], info["version"]), ("pstack", "1.0.2"))
        self.assertEqual(len(list((plugin / "skills").glob("*/SKILL.md"))), 52)
        for file in ("LICENSE", "LICENSE-superpowers", "LICENSE-cursor-team-kit", "NOTICE.md"):
            self.assertTrue((LIBRARY / file).is_file())


if __name__ == "__main__":
    unittest.main()
