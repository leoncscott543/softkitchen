"""Build Halo once and exercise its C build/run cycle in a disposable project."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class KernelTest(unittest.TestCase):
    def test_build_run_and_recover(self):
        halo = Path(__file__).resolve().parent
        suffix = ".exe" if os.name == "nt" else ""
        with tempfile.TemporaryDirectory(prefix="halo smoke ") as tmp:
            root = Path(tmp)
            source = root / "hello-world/main.c"
            wrapper = root / "build" / ("hello_halo" + suffix)
            product = root / "build" / ("hello" + suffix)
            cwd = root / "elsewhere"
            cwd.mkdir()
            source.parent.mkdir(parents=True)
            wrapper.parent.mkdir()
            shutil.copyfile(halo.parent / "hello-world/main.c", source)
            subprocess.run(
                ["rustc", "--edition=2024", halo / "main.rs", "-o", wrapper],
                cwd=cwd, check=True, timeout=60,
            )
            kernel = wrapper.read_bytes()

            def launch(*args):
                return subprocess.run(
                    [wrapper, *args], cwd=cwd, capture_output=True, text=True, timeout=30
                )

            self.assertFalse(product.exists())
            cold = launch()
            self.assertEqual(cold.returncode, 0, cold.stderr)
            self.assertEqual(cold.stdout, "Hello World ! 1+ 1 = 2\n")
            self.assertTrue(product.is_file())

            source.write_text('#include <stdio.h>\nint main(void) { puts("changed"); }\n')
            edited = launch()
            self.assertEqual(edited.returncode, 0, edited.stderr)
            self.assertEqual(edited.stdout, "changed\n")
            previous = product.read_bytes()

            source.write_text("#error broken_draft\n")
            broken = launch()
            self.assertNotEqual(broken.returncode, 0)
            self.assertIn("broken_draft", broken.stderr)
            self.assertEqual(broken.stdout, "")
            self.assertTrue(product.read_bytes() == previous, "Previous binary changed")

            source.write_text(
                '#include <stdio.h>\nint main(int argc, char **argv) {\n'
                '    if (argc != 2) return 1;\n    puts(argv[1]);\n    return 17;\n}\n'
            )
            recovered = launch("two words")
            self.assertEqual(recovered.returncode, 17, recovered.stderr)
            self.assertEqual(recovered.stdout, "two words\n")
            self.assertTrue(wrapper.read_bytes() == kernel, "Rust wrapper changed")


if __name__ == "__main__":
    unittest.main()
