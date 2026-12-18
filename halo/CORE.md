# Halo Core

[Kitchen](../KITCHEN.md) · [Architecture](ARCHITECTURE.md#5-design-memory-around-the-work) · [Read with Rust or MCP](HORIZON.md) · [Pool API](core/lib.rs) · [Measurements](MEASUREMENTS.md) · [Agent guide](../.agents/skills/halo-core/SKILL.md)

**Open a directory. Keep working in it.** Halo can start before the first file exists. One local pool connects each observed version to the things we learn about it. Hold an old observation, change a file twice and come back. The bytes under your finger should still be there.

```sh
cargo run --release --locked -- --core .
```

With a built executable, use `halo --core PATH`. The path defaults to the current directory. On Windows you can make a shortcut to `halo.exe` with `--core` in its arguments and drop a folder on it. No manifest, compiler, daemon, network or project setup is required. The ordinary [supervisor](RELEASE.md) is a separate command that can run software and write project history. Core holds its data in memory until you close it.

For [the same view in a program or an agent](HORIZON.md), keep a `Moment` in Rust or the `at` returned by `halo_query`. Use it with `halo_read` after an edit. To share the exact same session with another reader, [save a Core image](#save-one-moment) and open it with `halo --mcp --open FILE.core.halo`.

## Hold the stream

![A live build of 4,096 C functions. The reader pauses as the pool grows, filters for add instructions and follows one back to source](media/halo-stream.gif)

Watch the row count while the view says HOLD. The compiler keeps working. The reader catches up, narrows the stream to `op=add` and follows the selected instruction back to the expression that produced it. The [voices_build test](../tests/core_cli.rs) generates the same small project. See [measurements](MEASUREMENTS.md) for elapsed times and memory use.

## Follow one bit

![A recorded Halo Core session. The source changes, a compile fails, and a corrected build changes bit 3 of the second byte of a pinned instruction](media/halo-core.gif)

The recording uses [six lines of C](fixtures/dinner/main.c), Clang, Linux x86-64 and a 113 × 26 terminal. The pauses give you time to read. The numbers and rows come from the executable. Compiler versions, architectures and calling conventions can change the output.

```sh
cargo run --release --locked -- --core --build --query "kind=instruction" halo/fixtures/dinner
```

1. Find the linked instruction with the source `main.c:4` and the immediate value `2`. Here it was `mov esi,2h`. Press `p` to pin it. Enter opens its connections. Right selects the second byte. Enter on the source connection takes you to the line.
2. In the C file, change `1 + 1` to `9 +` and save. The held view stays put. Press Space to resume. Press `/`, enter `kind=diagnostic` and look at the compiler error. The first image is still addressable.
3. Save `9 + 1`. Filter for `op=mov` and choose the corresponding instruction in the new image. The second byte changed from `02` to `0A`. XOR gives `00001000`. Only bit 3 of that byte changed. The comparison concerns these two instructions alone. The user chose the pair.
4. Return the expression to `1 + 1`. Its source has a new occurrence and shares the original bytes. Press `q` to close.

Inspection compiles a staged copy of trusted source. **Halo never starts the generated product in Core.** The compiler can read external files and run tools with your permissions. A linked address here belongs to an image. No process address, execution count, runtime value or proof that an instruction ran follows from it.

## Keep a place in the stream

| Action | Keys |
| --- | --- |
| Hold the visible history or return to live | Space |
| Move and hold | Up, Down, PgUp, PgDn, Home |
| Inspect, follow, go back | Enter, Enter, Esc |
| Step through bytes | Left, Right |
| Pin or clear an instruction | `p` |
| Filter or jump | `/` then a filter, `#17` or `#115+1156` and Enter |
| Help, resume, quit | `?`, End, `q` |

The left number in `#115+1156` is the decimal ID of the address space. The right number is a hexadecimal address within it. An address in the middle of an instruction resolves to its start. Relocatable objects use section offsets. PE images use relative virtual addresses. ELF images use the linked virtual address relative to the object's base.

Use `NO_COLOR` for a monochrome view. A narrower terminal keeps the same selection and opens detail in place. The header continues to show current totals and build status while the body is held. Holding never holds a writer lock. The terminal samples changes at about 30 Hz and repaints only changed rows. The pipe emits records in publication order. A slow terminal can accumulate pending publications. Two newly arrived native objects can wait for analysis. If another arrives while that queue is full, look for `type=native-queue-full` and follow the link to its captured file.

### Query the pool

```sh
halo --core --once --query "kind=file head" .
halo --core --plain .
```

In the second command, try the following lines on standard input. Pick numbers from your session. Send output to a terminal or a file **outside** the watched tree.

```text
count kind=file head
find source=main.c:4
measure kind=instruction source=main.c:4
find "two words"
show main.c 4
pause
find rel=input
count kind=instruction type=x86_64
show #115+1156 1
diff 200 441
live
watch kind=diagnostic
stats
q
```

`measure` counts matching rows, sums the lengths of their byte ranges and shows the time between the first and last observations. Overlapping views contribute separately. `source=main.c:4` follows a direct correspondence to that exact line name. It includes older builds. A live match arrives with its first witness. A held query cannot use a link from the future.

`find` returns up to 32 newest matches and the total. `watch` replays the selected stream from the start. `show` accepts a path, ID or address plus an optional decimal byte offset. `stats` describes the living pool. While paused, inspection and searches stay within the held prefix. A query against a live stream can gain later observations.

| Question | Selection |
| --- | --- |
| What files are present now? | `kind=file head` |
| What did we know then? | `head at=120` |
| What changed in an interval? | `after=120 at=240` |
| Which paths still lack a readable observation? | `kind=gap head` |
| Which rows share a name or type? | `name="a directory/file.c"`, `type=rust` |
| What did the compiler map to this line? | `source="build/answer file.h:1" kind=field` |
| Where did we decode a move? | `op=mov type=x86_64` |
| Which views share a backing body? | `body=7` |
| Who used a record or supplied an input? | `from=12`, `to=35 rel=input` |
| Which links cite a particular scope? | `scope=4` |
| What was inferred or left unresolved? | `evidence=derived`, `kind=gap` |
| Which values belong to a typed producer? | `series=1` |

Spaces combine conditions. An unkeyed term searches for a case-sensitive substring in names. Name, type, kind, relation, endpoints, scope and body have indexes. The [planner](core/query.rs) starts from the shortest available list. `after` is exclusive and `at` is inclusive. A file head can also be a removal or a gap. The header counts all recorded gaps. The unresolved path count tracks just the paths whose latest observation is a gap. After a successful retry, `kind=gap` can still show how the earlier read failed. The IDs are local to the session epoch printed by the pipe.

## How the map grows

| Input | What enters the pool | Where the evidence ends |
| --- | --- | --- |
| [Any directory](inspect/worktree.rs) | Paths, membership, revisions, content blocks, directory entries, removals, gaps | Initial files are a baseline. A filesystem notification is a hint. Individual edits can be coalesced or missed. |
| [New native file](inspect/capture/native.rs) | Recognized objects and images, file-backed sections, object definitions and a bounded linear x86 or x86-64 decode | An external build supplies bytes. Source and invocation remain unknown. Identical arrivals share one interpretation. Existing baseline binaries remain byte views. |
| [C inspection build](inspect/capture/mod.rs) | Clang version and arguments, staged root C units, project dependencies, diagnostics, emitted LLVM IR, objects and linked image | The back end consumes the captured IR. The linker receives those objects. System headers, absolute includes, libraries and tools outside the staged tree lack complete coverage. |
| Standalone Rust inspection build | One rustc invocation emits dependency information, IR, object and image | These are sibling outputs. This path supports `main.rs` or `src/main.rs` without Cargo dependency resolution or build scripts. |
| [LLVM metadata](inspect/capture/ir.rs) | Types, fields, symbols and direct calls with selected type references and source coordinates | A small parser reads recognized debug metadata. The original IR remains available. |
| Linked code from an inspection build | DWARF rows connect source lines and statically decoded instructions, where available | No PDB reader yet. An image with no matched project lines has an explicit gap. A source line can have many matches or none. |
| [Typed values](core/lib.rs) | Producers can append individual `u64`, `i64` or `f64` values and homogeneous batches | Values are supplied by the caller. There is no runtime instrumentation. |

A file observation, instruction or measurement has its own ID. Each connection gets an ID of its own with endpoints, role, optional scope and evidence. Forward and reverse indexes return the same claim. `observed` records an observation. `declared` records an assertion such as a compiler dependency. `derived` records a calculation or interpretation. `unknown` marks a gap. A timestamp measures elapsed time since this pool opened. It cannot establish when someone edited a file.

## Save one moment

![The terminal holds row 880 while a new build reaches 1760. A one-bit change makes dinner for ten. Opening the saved file brings back dinner for two.](media/halo-history.gif)

This is a condensed replay of a Windows x86-64 terminal session. The commands, counts, record IDs, operands and bits come from the CLI. The headings, highlighting and pauses are for reading. Only the public dinner fixture was used.

From the repository root with Clang available, choose a new filename outside the fixture.

```sh
halo --core --once --build --query "source=main.c:4" --save dinner.core.halo halo/fixtures/dinner
halo --core --open dinner.core.halo --query "source=main.c:4"
```

Compare the IDs, elapsed times, operands and bits. The second command needs no compiler or project directory. Try it again with `--query "kind=field"` or `--query "head at=5"`. A second save to the same file fails. A truncated file fails before any rows are printed.

**A filter controls what you see. Saving includes the entire observed history through that moment.** The file can contain private sources, old versions, compiler commands, paths and diagnostics, including files since removed from the project. Keep it local. Choose a private directory. The checksum detects damage. It provides neither authentication nor encryption. This format is independent of the supervisor's restorable project document.

In `--core --plain`, try `pause`, edit a file, then type `save path with spaces.core.halo`. Paths here are literal, without shell quotes. The new edit stays out of the held export. Type `live` to catch up. Encoding and disk I/O occupy that terminal reader. Capture keeps working.

On Linux or Windows, `share` prints a second terminal command for a read-only view at the same boundary. Each share replaces the previous rendezvous. Exit with `q` to retire it. A peer that already opened the bytes can finish reading. Linux uses a sealed memory file and requires access to the owner's process file descriptors. Windows uses a temporary file that the system deletes on close. Keep the temporary directory private. A crash during initial creation could leave a file there. Ordinary Windows snapshots and sealed Linux shares are mapped. On other opens Halo reads into one owned buffer to protect readers from concurrent file truncation. No network service is involved.

See [the file layout and ownership rules](core/frozen/README.md).

## Run on this processor

`cargo halo-native` builds the local CLI into `target/native/release`. It may use instructions other machines do not support. Use `cargo build --locked --release --bin halo` for a portable build. The [CPU comparison](MEASUREMENTS.md#live-and-frozen-queries) explains the choice. Both builds use the same data format.

To read the same bytes from C, see [the borrowed C interface](abi/README.md). Its separate Zigbuild target leaves the normal CLI independent of Zig.

## Memory and limits

- [Immutable blocks](core/bytes.rs) hold up to 64 KiB. One directory indexes whole bodies and individual blocks. A SHA-256 match selects a candidate for byte comparison. When a complete file also appears as a block of another file, both can use the very same bytes. Ranges share storage with the parent and may span blocks. `Prepared::shared` can adopt an exact-size allocation when every block is new. For a partial repeat, keep the missing blocks separately so a short edit cannot pin a second copy of the file. `Bytes::contiguous()` borrows one slice when possible. `chunks()` always borrows. A lease keeps its bytes alive. Bit zero is the low bit of byte zero.
- [Aligned columns](core/columns.rs) hold row tags, dictionary IDs, three payload words and a timestamp. The writer can only fill unused cells. `Pool::stream` gives capture and a reader independent handles. A publication shares the same immutable columns all the way through the last visible row, even in a partial page. `Reader::advance` builds the posting lists away from the writer. The [index](core/index.rs) keeps an initial consecutive run inline and switches to sparse or dense Roaring containers for a dispersed tail. [Instruction starts](core/code.rs) use 64-bit masks and compact row numbers. Late starts stay in a sparse tree.
- `push_batch` validates type, epoch and capacity before publication. Every member has a distinct ID and the same receipt timestamp. The [separate column lab](lab/README.md) measures sharing with Arrow, DataFusion, Vortex and a loopback Zenoh peer. None are required to inspect a folder.
- The default session permits eight million rows and 512 MiB of distinct payload bytes. Columns, indexes, dictionary text, allocations and temporary buffers consume additional memory. Row exhaustion ends the CLI session. A rejected file becomes a gap when capacity permits. There is no automatic eviction or persistence.
- In a live session or with `--build`, the opening scan leaves up to 64 MiB for changes and compiler output. Plain `--once` can use the full budget. To avoid reading files that may not fit, Halo checks each file's length before reading its bytes. Even a duplicate can be deferred. Find these paths with `type=baseline-limit head`. A direct notification or a changed file stamp gives a path another chance. [Try a save while the scan is running](MEASUREMENTS.md#a-save-during-the-opening-scan).
- The observer reads regular files up to 64 MiB. It skips [common private names](document.rs), version-control metadata, staging directories and paths that cannot be represented in UTF-8. It records gaps for links, special files and unstable reads. It includes generated directories. It cannot identify every secret or defend against an adversarial filesystem. Keep source, command output and recordings private.
- A native watcher can queue 16,384 hints. The worker sorts and coalesces up to 1,024 at a time. Overflow increments a counter and requests a fresh read. A periodic metadata pass reconciles the tree. Polling provides a fallback. A 25 ms quiet interval coalesces build requests. One pending request can pick up a newer draft while the previous one compiles.
- Compiler artifacts are capped at 128 MiB each and captured log bytes at 1 MiB per action. The native reader bounds section and symbol counts and decodes at most 100,000 instructions per inspection artifact or 8,192 per new external artifact. A linear decode may include padding or data and can stop early. Treat the recorded bytes as the authority.

See [the tests and measurements](MEASUREMENTS.md) for the exact checks, costs and limits of the evidence.
