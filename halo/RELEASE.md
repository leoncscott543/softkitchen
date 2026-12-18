# Halo

Open Halo. Choose a trusted project folder. Press Enter.

Halo builds and runs the project, then watches for edits. Press Enter or Ctrl+C to stop. Your editor stays the same.

## Inspect any folder

Run `halo --core .` in a directory, even an empty one. Halo watches regular files and indexes their versions in memory. You can keep using your own builder. New native objects can appear as sections, symbols and x86 instructions. Inspection leaves the working directory and saved history alone. By default closing the session releases its data.

Press Space to hold or resume. Use arrows to move, Enter to inspect a row or follow a connection, left and right to step through bytes, and Esc to go back. Press `/`, type `kind=file head` or `op=mov`, then press Enter. Press `p` to pin an instruction and compare the next one. Press `?` for help or `q` to close. Set `NO_COLOR` for a monochrome view.

Use `halo --core --once .` for one listing or `halo --core --plain .` for a stream. Send `count kind=file head`, `show main.c`, `pause`, `live` or `q` on standard input. Redirect output outside the folder being watched.

Try `find source=main.c:4` or `measure kind=instruction` in a plain session. `save PATH.core.halo` writes a new local file outside the project. `share` on Linux or Windows prints a command for a second local reader. Both include **all captured records** up to the current or paused position, even when a filter hides some. They can expose private files and compiler output. Use only trusted local storage. Windows shares use a temporary file. Linux shares require access to the publishing process.

For a single pass, run `halo --core --once --save draft.core.halo hello-world` then `halo --core --open draft.core.halo --query "kind=file"`. Core snapshots use a separate format from restorable project documents. Keep the original source and project history.

To [read from a trusted MCP client](HORIZON.md), have it launch `halo --mcp DIR` or `halo --mcp --open draft.core.halo` over stdio. Ask `halo_query` for `{"select":"state"}`, then give `halo_read` a returned `id` and the same `at`. The client can read all captured history and may pass it to a model. Choose a folder or image you are willing to share.

For a trusted C or standalone Rust example, try `halo --core --build --query "kind=instruction" hello-world`. This compiles a temporary copy without launching the product. The compiler and linker run with your permissions. Source associations depend on debug information. Instruction bytes describe the recorded artifacts. Actual execution is outside the scope of Core.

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
