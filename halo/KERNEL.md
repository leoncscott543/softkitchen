# The first Halo kernel

[Softkitchen](../README.md) · [Why Halo](README.md#why-halo) · [Architecture](ARCHITECTURE.md) · [Rust source](main.rs) · [C product](../hello-world/main.c)

**Can Halo start before the product exists, build it from source, and stay with it until it exits?**

Yes, for one C file and one run at a time. The Rust executable owns that lifecycle. The C executable owns the behavior you experience, right down to the spaces in `Hello World ! 1+ 1 = 2`.

For a continuous session, use the [portable Halo CLI](RELEASE.md). This walkthrough keeps the original one-file experiment reproducible.

To inspect a new build while it happens, open [Halo Core](CORE.md#follow-one-bit). It keeps compiler outputs, source coordinates and instruction bytes together in memory. That inspection stops before launch.

## Run it

Start at the repository root. On x64 Windows use PowerShell 7, Rust with the MSVC toolchain, Clang, and the Visual Studio C++ build tools with a Windows SDK. The wrapper checks `C:\Program Files\LLVM\bin\clang.exe` first, then tries `clang` on `PATH`. There are no Rust package dependencies.

```powershell
New-Item -ItemType Directory -Force build | Out-Null
rustc --edition 2024 -O halo/main.rs -o build/hello_halo.exe && .\build\hello_halo.exe
```

```text
Hello World ! 1+ 1 = 2
```

That first command creates the output directory. The second builds the Rust host and starts it. Only Halo invokes the C compiler. Keep the host in `build/` because it resolves the source relative to its own executable.

Now edit the message in [`hello-world/main.c`](../hello-world/main.c), save, and run just the host again.

```powershell
.\build\hello_halo.exe
```

Clang reads your edit on the next launch. The Rust host stays the same. It exits after the product exits, so there is no file watcher to stop.

The [standalone C project](../hello-world/CMakeLists.txt) builds from the same source with `cmake -S hello-world -B build/standalone` followed by `cmake --build build/standalone`. Halo calls Clang directly and does not need CMake.

## What one launch does

```text
hello_halo.exe    Rust host
  |
  +-- clang       compiles and links ../hello-world/main.c
  |     |
  |     +-- failure    report diagnostics and stop
  |     +-- success    hello-<host-pid>.exe
  |
  +-- rename the candidate to hello.exe
  +-- hello.exe   run the C main with the caller's arguments and console
  |
  +-- return the product's exit code
```

The initial wrapper could only start an existing executable. Moving compilation inside the launch gives Halo a place to observe the transition from editable source to a physical product. The two executables remain independent. You can run `build/hello.exe` directly to compare the most recent successful build with the current draft.

| What happens | What the caller sees | What remains in `build/hello.exe` |
| --- | --- | --- |
| First successful build | The product's output and exit code | The newly built product |
| A later edit fails to compile | Compiler diagnostics and failure status, no stale product output | The previous binary |
| A build succeeds but the product returns an error | The new product's output and error status | The new binary |

The last row is the gap between this prototype and the [law of continuity](ARCHITECTURE.md#the-law-of-continuity). A successful link is enough to replace the file today. Preserving the last *viable* version across a bad launch will require testing a candidate before accepting it. Use one launcher at a time in a given build directory. The final executable path is shared.

## Check the boundary

With Python 3 available, run the [smoke test](test_kernel.py) from the repository root.

```powershell
python halo/test_kernel.py
```

It builds a separate host in a temporary directory, starts with no product, changes the C behavior, breaks the build, and recovers. It checks arguments and exit status without editing the checked-in fixture or replacing your local build.

## Where did the addition go?

The C source contains a literal label and a separate expression.

```c
printf("Hello World ! 1+ 1 = %d\n", 1 + 1);
```

Seeing `2` on the console tells us what appeared. To find out when the addition happened, ask the same compiler for its intermediate representation.

```powershell
$clang = 'C:\Program Files\LLVM\bin\clang.exe'
if (-not (Test-Path -LiteralPath $clang)) { $clang = 'clang' }
& $clang -std=c17 -O0 -S -emit-llvm hello-world/main.c -o - | Select-String 'call.*@printf'
```

In the Windows x64 run with Clang 22.1.8, the call already passed the constant `i32 noundef 2`. Even at `-O0`, the expression had been folded by the time Clang produced LLVM IR. Looking for a runtime addition would miss the explanation.

This command performs a separate inspection build. Halo does not yet capture IR from the invocation that produced the running binary. That distinction is the first provenance problem.

## Where this fits

This implements a small part of **Engine** and a real **Product** in the [five-layer design](ARCHITECTURE.md#five-layers). The operating system supplies the process boundary and console. No resident daemon, execution trace, persistent history, or analytical runtime is running behind the scenes.

The next useful observation would link one source snapshot, compiler invocation, artifact digest, and run result. Then someone could select that printed `2` and start asking which transformation produced it, even after the source changes.
