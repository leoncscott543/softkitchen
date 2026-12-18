"""Answer one missing-header question using only the supplied observations."""

import json
import re
import sys


def explain(records):
    files = records["restored"]
    missing = []
    for number, line in enumerate(files["main.c"].splitlines(), 1):
        include = re.fullmatch(r'\s*#\s*include\s+"([^"]+)"\s*', line)
        if include and include[1] not in files:
            missing.append((number, include[1]))
    if len(missing) != 1:
        raise ValueError("Expected one missing quoted include in the restored example")
    number, header = missing[0]
    result = {
        "subject": records["subject"],
        "changed": records["launch"]["changed"],
        "observed_output": records["launch"]["stdout"],
        "readme": files["README.md"].strip().splitlines()[-1],
        "restored_files": sorted(files),
        "include": f"main.c:{number}",
        "missing_input": header,
        "original_contents": None,
    }
    # The source and file list alone cannot establish what the compiler said.
    for line in records.get("compiler", "").splitlines():
        if re.fullmatch(rf"main\.c:{number}:\d+: fatal error: '{re.escape(header)}' file not found", line):
            result["compiler_diagnostic"] = line
            break
    return result


if __name__ == "__main__":
    json.dump(explain(json.load(sys.stdin)), sys.stdout)
