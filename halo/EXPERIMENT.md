# The jumping note

[Softkitchen](../README.md) · [Halo](README.md) · [Architecture](ARCHITECTURE.md)

**Can two native builds point to the same line of source, put a function at the same relative address, and disagree about what your hand just did?**

Yes. Here is a small way to see it without building Halo first.

## The gesture

Imagine a music editor with grid lines every eight ticks. You drag a note to tick 100, exactly halfway between 96 and 104. The preview places it at 96. When you release it, the note jumps to 104.

The editor is hypothetical. The two functions below are real native code. Both receive the same integer position, so we can rule out motion between calls in this test. Both builds use the same source file. We change one definition supplied by the build command.

| Build | Preview at 100 | Release at 100 | Disagreements across ticks 0–4095 |
| --- | ---: | ---: | ---: |
| `RELEASE_BIAS=4` | 96 | 104 | 512 |
| `RELEASE_BIAS=3` | 96 | 96 | 0 |

In a local run, both `release` functions mapped to `grid.c:6:16` at relative address `0x1010`. Their DLL hashes differed. The values and counts are the checks to reproduce. Addresses, debug locations, and hashes can change with the build environment.

## Reproduce it

Use the following blocks in order in one **PowerShell 7.4+** session on x64 Windows. The recorded run used PowerShell 7.7, 64-bit Python 3.11.9, and LLVM 22.1.8. Adjust `$llvm` if needed. The commands build in a new temporary directory and print its path. They leave the files there for inspection.

### 1. Build the two images

We keep [Clang's textual LLVM IR](https://clang.llvm.org/docs/Toolchain.html) and feed that exact file into the object build. Each DLL has its own intermediate artifacts. The linker keeps the two functions separate even when their bodies agree.

```powershell
$llvm = 'C:\Program Files\LLVM\bin'
$lab = New-Item -ItemType Directory -Path (
    Join-Path ([IO.Path]::GetTempPath()) ("halo-grid-" + [guid]::NewGuid())
)
$lab.FullName

@'
__declspec(dllexport) unsigned preview(unsigned x) {
    return ((x + 3u) / 8u) * 8u;
}

__declspec(dllexport) unsigned release(unsigned x) {
    return ((x + RELEASE_BIAS) / 8u) * 8u;
}
'@ | Set-Content -LiteralPath "$lab\grid.c" -Encoding ascii

& {
    $ErrorActionPreference = 'Stop'
    $PSNativeCommandUseErrorActionPreference = $true
    Push-Location -LiteralPath $lab.FullName
    try {
        foreach ($bias in 4, 3) {
            $name = "grid$bias"
            & "$llvm\clang.exe" -O2 -gdwarf-4 "-DRELEASE_BIAS=$bias" -S -emit-llvm grid.c -o "$name.ll"
            & "$llvm\clang.exe" -O2 -c "$name.ll" -o "$name.obj"
            & "$llvm\lld-link.exe" /dll /noentry /nodefaultlib /debug:dwarf /opt:noicf "/out:$name.dll" "$name.obj"
        }
    } finally {
        Pop-Location
    }
}
Get-FileHash "$lab\grid*.dll" | Format-List Path, Hash
```

### 2. Call both versions in one process

The Python driver holds both libraries open, calls their exports, and asks [LLVM's symbolizer](https://llvm.org/docs/CommandGuide/llvm-symbolizer.html) to resolve each entry point against its own image. It checks **which** ticks disagree, including every midpoint.

```powershell
@'
import ctypes as c
from pathlib import Path
import subprocess
import sys

lab, llvm = map(Path, sys.argv[1:])
images = {b: c.CDLL(str(lab / f"grid{b}.dll")) for b in (4, 3)}

for bias, dll in images.items():
    for fn in (dll.preview, dll.release):
        fn.argtypes = [c.c_uint]
        fn.restype = c.c_uint

    entry = c.cast(dll.release, c.c_void_p).value
    rva = entry - dll._handle
    misses = [x for x in range(4096) if dll.preview(x) != dll.release(x)]
    print(f"grid{bias}.dll  RVA={rva:#x}  x=100  {dll.preview(100)} -> "
          f"{dll.release(100)}  mismatches={len(misses)}", flush=True)
    assert misses == (list(range(4, 4096, 8)) if bias == 4 else [])
    assert (dll.preview(100), dll.release(100)) == (96, 104 if bias == 4 else 96)

    where = subprocess.check_output([
        str(llvm / "llvm-symbolizer.exe"), f"--obj={dll._name}",
        "--relative-address", hex(rva)
    ], text=True)
    print(where.strip())
    assert "release" in where and "grid.c:" in where
'@ | python - $lab.FullName $llvm
if ($LASTEXITCODE -ne 0) { throw "Grid comparison failed" }
```

Here `entry` is the address of the exported function in this process. On Windows, the [module handle](https://learn.microsoft.com/en-us/windows/win32/winprog/windows-data-types) exposed by [Python's ctypes](https://docs.python.org/3/library/ctypes.html) gives us the loaded image base. Subtracting it yields a [relative virtual address](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format) (RVA). A file offset on disk is a different coordinate.

### 3. Find the difference

```powershell
Select-String -Path "$lab\grid*.ll" -Pattern '@release\(', 'add i32', 'and i32'
& "$llvm\llvm-objdump.exe" -d "$lab\grid4.dll" "$lab\grid3.dll"
```

Look inside `release`. On the tested toolchain, the arithmetic survived optimization in three forms.

| Representation | Jumping build | Consistent build |
| --- | --- | --- |
| Compiler input | `-DRELEASE_BIAS=4` | `-DRELEASE_BIAS=3` |
| LLVM IR | `add i32 %0, 4` | `add i32 %0, 3` |
| x86-64 instruction bytes | `8d 41 04` | `8d 41 03` |

Both then clear the low three bits, rounding the adjusted input down to a multiple of eight. At tick 100, adding four gets us to 104. Adding three leaves us at 103, which rounds down to 96. This explains why the builds disagree at every midpoint and nowhere else in the tested range.

## What Halo should add

The [first kernel](KERNEL.md) can already build and launch a single C program. This experiment runs separately. Its two sets of measurements give us concrete inputs for the proposed [incremental viewport](ARCHITECTURE.md#incremental-views).

Today a person has to keep track of the command, IR, DLL, loaded function, and return value by hand. The first Halo test is to connect them automatically, keep the two histories separate, and let someone else reopen the exact comparison.

This exercise observes function inputs and returns. It looks up an entry address and inspects static disassembly. It does **not** trace each instruction, record every compiler pass, or measure the cost of a live observer.

One design question survives the experiment. Should ties go earlier or later? The checks above expect the preview to favor 96. A design where both functions add four would be just as consistent and would keep the note at 104. Deciding which version feels better takes us back to [the person playing the instrument](../README.md).
