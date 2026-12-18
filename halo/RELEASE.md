# Halo

Open Halo. Choose a trusted project folder. Press Enter.

Halo builds and runs the project, then watches for edits. Press Enter or Ctrl+C to stop. Your editor stays the same.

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

The document holds source revisions, including regular files in the watched tree. Identical content is stored once. Each revision can contain up to 50,000 files and 128 MiB. The store is local and unencrypted. It skips links, common generated directories, version control metadata, other Halo documents and some private files such as `.env` and private keys. It does not apply every ignore rule or detect every secret. Treat the entire history as private.

A saved launch means a process started. It can still fail. Halo polls for stable changes, so transient edits and some rewrites that preserve file metadata can be missed. External tools, process memory, installed packages, file permissions and every individual CPU instruction are outside this snapshot.

Only open projects you trust. Their build scripts and programs run with your permissions and may access the network. Use `--restore` to inspect a copy without running it.
