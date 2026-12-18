# Halo

Open Halo. Choose a trusted project folder. Press Enter.

Halo builds and runs the project, then watches for edits. Press Enter or Ctrl+C to stop. Your editor stays the same.

## Inspect any folder

Run `halo --core .` in a directory, even an empty one. Halo watches regular files and indexes their versions in memory. You can keep using your own builder. New native objects can appear as sections, symbols and x86 instructions. Inspection leaves the working directory and saved history alone. By default closing the session releases its data.

Press `*` to unfold the tree and `z` for a full pane. Ctrl+P finds a file or `path:line`. Use arrows to move, Enter to open and Esc to go back. `b` opens bytes. Step with Left and Right, then `[` and `]` for bits. Press `p` to pin an instruction for comparison. Space holds or resumes. `s` opens the stream and `/` accepts `kind=file head` or `op=mov`. Press `f` for fields, `x` to find records with the same value and `u` to inspect the session totals. Press `:` for actions, `?` for keys and `q` to close. Set `NO_COLOR` for monochrome or `HALO_NO_MOTION` for still controls.

Use `halo --core --once .` for one listing or `halo --core --plain .` for a stream. Send `count kind=file head`, `tree`, `line main.c:4`, `links #17`, `fields #17`, `show main.c`, `pause`, `live` or `q` on standard input. Redirect output outside the folder being watched.

Try `find source=main.c:4` or `measure kind=instruction` in a plain session. `save PATH.core.halo` writes a new local file outside the project. `share` on Linux or Windows prints a command for a second local reader. Both include **all captured records** up to the current or paused position, even when a filter hides some. They can expose private files and compiler output. Use only trusted local storage. Windows shares use a temporary file. Linux shares require access to the publishing process.

For a single pass, run `halo --core --once --save draft.core.halo hello-world` then `halo --core --open draft.core.halo --query "kind=file"`. Core snapshots use a separate format from restorable project documents. Keep the original source and project history.

For a trusted C or standalone Rust example, try `halo --core --build --query "kind=instruction" hello-world`. This compiles a temporary copy without launching the product. The compiler and linker run with your permissions. Source associations depend on debug information. Instruction bytes describe the recorded artifacts. A static instruction does not establish execution.

`halo --core --events LOG DIR` reads a private CPython log outside the project. It never runs the script. The optional [recorder in the source checkout](https://github.com/leoncscott543/softkitchen/blob/main/halo/CORE.md#watch-a-line-execute) runs trusted scripts and reports opcode visits and selected integers. Use `,` and `.` on a VM row to step through one run. Press `r` to play or pause at two steps per second. Keep the log private and inspect `type=events` for gaps.

Treat the terminal and any captures as private. This mode includes generated files, skips common private names and links, and cannot detect every secret. It caps a worktree file at 64 MiB, unique payloads at 512 MiB and a session at eight million rows. Inspect `kind=gap` for missing observations and `kind=gap head` for paths that remain unresolved. A scan and filesystem notifications can miss intermediate edits.

Opening a large folder live or with `--build` leaves up to 64 MiB for new work. Use `type=baseline-limit head` to find files deferred on the first pass. Save a file to give it another chance, or open a smaller folder for more coverage. See [memory and limits](CORE.md#memory-and-limits).

## One project, one file

The first time a detected program starts in watch mode, Halo creates a file named after its folder, such as `hello-world.halo`. Keep working in the same folder. When you save, Halo records the files it saw and whether the new program launched. A failed build leaves the previous process running and the broken draft available for inspection.

Open the folder or its `.halo` file to continue. You can also drag the document onto Halo on Windows. To move your work, stop Halo and copy the document into an empty folder. Open it there to restore the latest saved files and resume. Your machine still needs the project's normal compiler, runtime and dependencies.

## A few commands

Run the executable by its local name, such as `.\Halo.exe` in PowerShell or `./Halo.exe` in Bash. These examples use `halo` for short.

```sh
halo hello-world
halo hello-world/hello-world.halo
halo --history hello-world/hello-world.halo
halo --restore hello-world/hello-world.halo recovered 1
halo --once hello-world
halo . --exec cargo test
halo --readme README.md
```

Close the watch session before opening history or restoring a copy. History shows the project ID, revision, launch outcome and Unix time in milliseconds. Restore creates a new folder. Omit the revision for the latest draft. Use `--readme` alone to read this guide or `--license` to see the license terms.

## What Halo recognizes

Choose a folder with one entry point. Halo recognizes single-file C or C++ (`main.c`, `main.cpp`, `main.cc`, `main.cxx`), Rust (`main.rs` or Cargo), Go (`main.go` or a root package), Java (`Main.java`), Python (`main.py` or `__main__.py`) and Node.js (`index` or `main` with a JS, MJS or CJS extension). On Windows, the C default is Clang with a platform SDK. Set `CC` or `CXX` to choose a different compiler.

Use `--` to pass arguments. Use `--once` for interactive input and the program's exit status. Use `--exec` for your own foreground command. These last two modes leave project history alone. Custom commands restart immediately on an edit. In watch mode, Halo uses standard input and forcibly stops supervised tasks on replacement or shutdown.

## What travels with you

An agent can keep files in `.codex-attachments` inside your project. Halo skips those folders when watching a project, inspecting it in Core and saving new revisions. Older documents can still contain those files and restore them. Keep an old document private even after adding a new revision.

The document holds source revisions, including regular files in the watched tree. Identical content is stored once. Each revision can contain up to 50,000 files and 128 MiB. The store is local and unencrypted. It skips links, common generated directories, version control metadata, other Halo documents and some private files such as `.env` and private keys. It does not apply every ignore rule or detect every secret. Treat the entire history as private.

A saved launch means a process started. It can still fail. Halo polls for stable changes, so transient edits and some rewrites that preserve file metadata can be missed. External tools, process memory, installed packages, file permissions and every individual CPU instruction are outside this snapshot.

Only open projects you trust. Their build scripts and programs run with your permissions and may access the network. Use `--restore` to inspect a copy without running it.
