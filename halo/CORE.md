# Halo Core

[Kitchen](../KITCHEN.md) · [Architecture](ARCHITECTURE.md#5-design-memory-around-the-work) · [Pool API](core/lib.rs) · [Measurements](MEASUREMENTS.md) · [Agent guide](../.agents/skills/halo-core/SKILL.md)

**Open a directory. Keep working in it.** Halo can start before the first file exists. One local pool connects each observed version to the things we learn about it. Hold an old observation, change a file twice and come back. The bytes under your finger should still be there.

```sh
cargo run --release --locked -- --core .
```

With a built executable, use `halo --core PATH`. The path defaults to the current directory. On Windows you can make a shortcut to `halo.exe` with `--core` in its arguments and drop a folder on it. No manifest, compiler, daemon, network or project setup is required. The ordinary [supervisor](RELEASE.md) is a separate command that can run software and write project history. Core holds its data in memory until you close it. A [saved snapshot](#save-one-moment) is opt-in.

## Explore a project

On a desktop terminal, start with the folder tree. Use `+` and `-` to change depth. Press `*` to open all levels and `_` to return to the top. Large projects start folded. `--goto src/main.rs:12` gives those entries priority during the opening scan. The file opens as soon as it arrives. If you have already moved somewhere else, the reader keeps your choice. Press `z` on the tree for a wider view with direct entry counts, file sizes and the time each path was observed. Select a size to inspect the length field itself. Press `z` again to bring the other panes back.

During a large scan a name followed by `…` is waiting for a read. Press Ctrl+P, type part of its path or `path:line` and press Enter. That file moves ahead in the queue. The header counts files with contents. The tree can already show more names. Hold the view before the read and the entry stays a name until you resume.

Select a file and press Enter. Move to a line. **Flow** shows the instructions, calls, metadata and reported events connected to that particular version of the file. Several rows can belong to one line. An unmapped line shows its own bytes. Press `i` on the source to see those original bytes even when a mapping exists.

Select a folder to see its history, or press `o` in a file. `v` cycles through All, Code, Runs and Data. History includes earlier versions within that path. Press `g` on a mapped row to visit its exact source. Esc returns to the previous selection. Unattributed records remain available in the stream.

## Watch a line execute

![Three calls to next_count, the observed operands and the selected byte in a recorded Windows terminal session](media/halo-events.gif)

From a checkout with CPython 3.11 or newer, run these commands in a terminal. The demo executes the [bundled counter](fixtures/counter/main.py), opens its reader on line 5 and removes its temporary log on exit.

```sh
cargo build --release --locked --bin halo
python -B scripts/trace_python.py --demo
```

Watch `current = previous + 1` run three times. In the recording, the last store has `current = 3`. Press `d` to follow the value, then `b` to inspect its eight bytes. The low two bits of byte zero are set. Press `g` to return to the store's source. The example uses CPython 3.11. Other versions can report different opcodes and event counts.

Select a `VM` row and use `,` and `.` to step backward and forward. The arrows beside `play` do the same thing. Try it across the assignment on line 5 and the return on line 6. Press `r` to replay from there or pause. This is a reading speed of two events per second. The recorder supplies order. It does not measure instruction durations. Replay follows the selected run up to the held boundary. Press Esc once to leave playback, or End to return live.

The bar under the bytes follows one run. The diamond marks the selected opcode. Dots mark other reports for the same line. A single cell may cover several opcodes. Click a dot to visit one of them, drag to seek or roll the wheel to step. F7 and F8 jump to the first and last reports. Click the run number to inspect the declaration and the source digest.

For your own **trusted** script, give the [recorder](../scripts/trace_python.py) a new, private log outside the script's folder. It executes the script with your permissions and changes its timing. Start the second command in another terminal once the file exists, or run it later to replay the observations. In these examples the project root is the directory containing `main.py`.

```sh
python -B scripts/trace_python.py project/main.py target/session.log
halo --core --events target/session.log project
```

- `VM` means the recorder received a CPython event **before dispatch**. Its two bytes come from the code object's public `co_code`. The event alone cannot establish completion, specialized interpreter instructions or native CPU execution. Sequence numbers order events within this one log. Halo's timestamps measure ingestion.
- The recorder covers the calling thread and code objects compiled from that script. It excludes imported code, dynamically compiled code, other threads and native calls. For supported load, store and return opcodes it reports exact signed 64-bit integers when available. A store value is read at the next opcode in that frame. The little-endian bytes are Halo's encoding of the reported number. Python's stack and object memory are outside the recording.
- A log declares its run. The reader trusts its contents. The filename and SHA-256 digest identify the captured source at the first log byte. A mismatch leaves a gap and keeps the reported operations separate. Editing the file later cannot reassign them. A live reader waits at an unfinished log. Use `--once --events` to check the final file for truncation.
- One log holds at most 16,384 events and 2 MiB, with a 512-byte line limit. Use an LF or CRLF script up to 1 MiB. Reaching a recording limit ends observation and lets the script continue. Query `type=events` for trace gaps. Treat logs, recordings and saved sessions as private. They can contain filenames, function names and values.

## Hold the stream

![A live build of 4,096 C functions. The reader pauses as the pool grows, filters for add instructions and follows one back to source](media/halo-stream.gif)

Press `s` to open the stream. In this earlier recording, watch the row count while the view says HOLD. The compiler keeps working. The reader catches up, narrows the stream to `op=add` and follows the selected instruction back to the expression that produced it. The [voices_build test](../tests/core_cli.rs) generates the same small project. See [measurements](MEASUREMENTS.md) for elapsed times and memory use.

## Follow one bit

![A Windows terminal holds a compiled instruction through a failed edit and compares the second byte after recovery](media/halo-explorer.gif)

Run this in a disposable checkout with Clang and a working system linker. The recording uses [six lines of C](fixtures/dinner/main.c) in a small mixed folder, Windows x86-64 and a 120 × 28 terminal. The pauses give you time to read. Compiler versions, architectures and calling conventions can change the output.

```sh
cargo run --release --locked -- --core --build --goto main.c:4 halo/fixtures/dinner
```

1. In Flow, select the linked instruction with the immediate value `2`. Here it was `mov edx,2h`. Press `p` to pin it. Click bit 3 of byte 1, or press `b`, Right and `[` three times. The bit reads zero.
2. In the file, change `1 + 1` to `9 +` and save. The held view stays put while the header reports the failed build. Press Space and click the failure status, or enter `kind=diagnostic` after pressing `/`. The first image is still addressable.
3. Return with Esc. Save `9 + 1`. Choose the corresponding instruction in the new image. The second byte changed from `02` to `0A`. XOR gives `00001000`. Only bit 3 of that byte changed. The comparison concerns the two instructions you chose.
4. Restore `1 + 1`. The source has a new occurrence and shares the original bytes. Press `q` to close.

Inspection compiles a staged copy of trusted source. **Halo never starts the generated product in Core.** The compiler can read external files and run tools with your permissions. `ASM` means static decode. A linked address belongs to an image. No process address, execution count or proof that the instruction ran follows from it.

## Keep a place in the stream

Press `:` or Ctrl+K for searchable actions. Type `instruction`, `input` or `execution` to see a count and open the matching records. The count uses the same held position as the reader. While the body is held, the header continues to show current totals and build status.

Press `/` and type `source=main.py:5 type=execution`. Press Enter to watch the filter or choose a recent match to hold it. Press `f` on an opcode and `x` on its body field. The preview shows the other records backed by those bytes. Press `u` or click the memory figure to inspect a snapshot of the live totals. Move from a counter to its bytes and bits with the same controls. Reopen it to refresh.

| Action | Keys |
| --- | --- |
| Move between panes | Tab, Shift+Tab, or `1` to `5` |
| Move by row or page | Up, Down, PgUp, PgDn, Home |
| Inspect, follow, go back | Enter, Enter, Esc |
| Find a file, go to a line, edit the current query | Ctrl+P, Ctrl+G, Ctrl+L |
| Maximize a pane or restore the layout | `z` or F11 |
| Hold, resume or return live | Space, End |
| Switch between explorer and stream | `s` |
| Filter or jump by ID, address or bit | `/` then `op=mov`, `#17`, `#115+1156` or `#17@1.3` |
| Inspect a record, open its claim, visit exact source | `i`, `c`, `g` |
| Follow a displayed input or output, open links, inspect fields | `d`, `l`, `f` |
| Step bytes, skip 16 bytes, step bits | `b` then Left or Right, Ctrl+Left or Ctrl+Right, `[` or `]` |
| Step through reported opcodes, play or pause | `,` and `.` or F9 and F10, `r` |
| First and last opcode in the run | F7 and F8 |
| Find records sharing a field, inspect session totals | `x` in Fields, `u` |
| Pin or clear an instruction | `p` |
| Change pane sizes and reset | Alt+arrows, Ctrl+Alt+Left or Right, `0` |
| Toggle motion, show help, quit | `m`, `?`, `q` |

Click a row to select it and double-click to open it. A link arrow follows the target. The role opens the claim with both endpoints and its scope. Right-click goes back. Drag a divider, scrollbar or bit cursor. The wheel moves the pane underneath it. Ctrl+wheel changes tree depth.

`#17@1.3` selects byte 1 and bit 3 of record 17. Byte and bit indexes start at zero. Bit zero is the low bit. In `#115+1156` the left number is the decimal ID of the address space and the right number is a hexadecimal address inside it. An interior address selects that exact byte. Relocatable objects use section offsets. PE images use relative virtual addresses. ELF images use linked virtual addresses relative to the object's base.

Green marks live activity and reported VM events. Cyan follows the selection and its links. Amber marks a hold or missing evidence. Red marks an error. Set `NO_COLOR` for a monochrome view or `HALO_NO_MOTION` to start with effects off. Narrower terminals keep the same selection and open detail in place. Input wakes the terminal immediately. The display samples changes at about 30 Hz and sends changed cells. The pipe emits records in publication order. A slow terminal can accumulate pending publications. Two newly arrived native objects can wait for analysis. If another arrives while that queue is full, look for `type=native-queue-full` and follow the link to its captured file.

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
tree
line main.c:4
links #17
fields #17
fields #17 0 0
show #17@1.3
pause
find rel=input
count kind=instruction type=x86_64
show #115+1156 1
diff 200 441
live
watch kind=diagnostic
stats
stats bits
q
```

`tree`, `line` and `links` return up to 32 rows per page. Append a skip count for the next page, as in `tree 32`. Use `line #17:4` for the fourth line of a specific file observation. `links` includes claim IDs. Follow them with `show` to see the direction, role, endpoints and scope. `fields` lists the fields of a record. Pick a field index and a byte offset for a closer look. Text is UTF-8 and scalar numbers use little-endian encoding. These bytes describe the field value, independent of the host memory layout.

`measure` counts matching rows, sums the lengths of their byte ranges and shows the time between the first and last observations. Overlapping views contribute separately. `source=main.c:4` follows a direct correspondence to that exact line name. It includes older builds. A live match arrives with its first witness. A held query cannot use a link from the future.

`find` returns up to 32 newest matches and the total. `watch` replays the selected stream from the start. `show` accepts a path, ID or address plus an optional decimal byte offset. `stats` describes the living pool. `stats bits` encodes the live counters as unsigned 64-bit integers, low byte first. While paused, inspection and searches stay within the held prefix. A query against a live stream can gain later observations.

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
| [CPython log](inspect/events.rs) | Declared run, reported opcode visits, source links and selected signed integers | A separate [recorder](#watch-a-line-execute) executes the trusted script. Pre-dispatch events describe the interpreter. |
| [Typed values](core/lib.rs) | Producers can append individual `u64`, `i64` or `f64` values and homogeneous batches | Values are supplied by the caller. A series alone carries no execution evidence. |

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
- The interactive opening scan can publish one `type=dir-entry` record for a file awaiting its first read. Inspect its name and time with `f`. Its `at path` link looks up the head of the path at the reader's boundary. A replacement can occupy that name before the first read. Plain and one-shot capture skip this extra row.
- In a live session or with `--build`, the opening scan leaves up to 64 MiB for changes and compiler output. Plain `--once` can use the full budget. To avoid reading files that may not fit, Halo checks each file's length before reading its bytes. Even a duplicate can be deferred. Find these paths with `type=baseline-limit head`. A direct notification or a changed file stamp gives a path another chance. [Try a save while the scan is running](MEASUREMENTS.md#a-save-during-the-opening-scan).
- The observer reads regular files up to 64 MiB. It skips [common private names](document.rs), version-control metadata, staging directories and paths that cannot be represented in UTF-8. It records gaps for links, special files and unstable reads. It includes generated directories. It cannot identify every secret or defend against an adversarial filesystem. Keep source, command output and recordings private.
- A native watcher can queue 16,384 hints. The worker sorts and coalesces up to 1,024 at a time. Overflow increments a counter and requests a fresh read. A periodic metadata pass reconciles the tree. Polling provides a fallback. A 25 ms quiet interval coalesces build requests. One pending request can pick up a newer draft while the previous one compiles.
- Compiler artifacts are capped at 128 MiB each and captured log bytes at 1 MiB per action. The native reader bounds section and symbol counts and decodes at most 100,000 instructions per inspection artifact or 8,192 per new external artifact. A linear decode may include padding or data and can stop early. Treat the recorded bytes as the authority.

See [the tests and measurements](MEASUREMENTS.md) for the exact checks, costs and limits of the evidence.
