# What does Halo cost?

[Core](CORE.md) · [Memory design](ARCHITECTURE.md#5-design-memory-around-the-work) · [CPU benchmark](core/bench.rs) · [Whole projects](../tests/core_cli.rs) · [Column lab](lab/README.md)

These are local release builds from 2026-12-18. Windows x86-64 used Rust 1.98 and Clang 22. Linux x86-64 under WSL used Rust 1.99 and Clang 18 on the same machine. Clocks, cache pressure, toolchains and filesystems matter. Treat the numbers as a reproducible starting point. There is no hard deadline guarantee.

## From a directory to a bit

The [large build](media/halo-stream.gif) starts with 4,096 generated C functions, a header and a caller. The test asks for a named field, counts 17 IR modules, 17 objects and one linked image, and checks the instruction index. On Linux it follows a source coordinate in the last unit. The timer starts before launching Core and stops when the pipe delivers build completion. File generation precedes the timer.

| One run | Windows | Linux |
| --- | ---: | ---: |
| Open, inspect, link and publish | 2.956 s | 1.710 s |
| Published records | 218,196 | 238,860 |
| Static instruction rows | 65,548 | 73,744 |
| Unique payload bytes | 8,031,489 | 7,247,184 |
| Allocated column bytes | 6,793,216 | 7,428,096 |
| Posting payload bytes | 2,562,310 | 2,745,728 |
| Address index payload bytes | 360,832 | 393,616 |
| Reported gaps / lost hints | 0 / 0 | 0 / 0 |

Instruction rows include object code and the linked view. A linear decode can encounter data or padding. Neither host executed this product. Differences between the targets are expected. The GIF samples the terminal and changes the pauses for readability.

A separate test starts with an empty folder. It writes 10,000 files, each 64 bytes, cycling through 16 patterns. It checks consecutive pipe IDs through the last distinct file, queries current file heads and inspects the last file's first byte. Both hosts received all 10,000 names and retained **1,024 distinct bytes** of the 640,000 submitted file bytes.

| Same burst | Windows | Linux |
| --- | ---: | ---: |
| Write all files while observed | 3,548.13 ms | 740.58 ms |
| Start of writing through receipt of all files | 3,684.44 ms | 744.91 ms |
| Read retries / reported gaps / lost hints | 0 / 0 / 0 | 41 / 2 / 0 |
| Unresolved paths at the end | 0 | 0 |

The two intervals overlap. The Linux run kept two gaps in history while the current file index recovered both paths. These initial runs used a 4,096-hint queue. This checks convergence and stream delivery. Rapid edits can coalesce, transient reads can still fail, and the watcher cannot prove that it saw every intermediate state.

### How much room should a burst get?

The static Linux x86-64 build with musl exposed queue pressure on the same 10,000-file test. All trials recovered the final files. The original queue overflowed in one of five repeats. It reported 3,160 lost hints in that run, then reconciled. We compared it with a larger bounded channel, plus three ways to coalesce by path. The times below cover writing, observing and draining. The runs were sequential, so system load and write rate can vary between groups.

| Trial | Runs | Median ms | Slowest ms | Runs with lost hints |
| --- | ---: | ---: | ---: | ---: |
| Original 4,096 hints and up to 4,096 per batch | 5 | 577 | 1,227 | 1 |
| Shared set of 4,096 pending paths | 7 | 712 | 1,351 | 1 |
| Original channel with a reusable sorted vector | 8 | 1,127 | 1,310 | 6 |
| Two growing vectors, up to 16,384 queued paths | 9 | 746 | 779 | 0 |
| **16,384 hints and up to 1,024 per batch** | **9** | **615** | **663** | **0** |

We chose the last configuration. The producer has room to run while the reader sorts a smaller set. This spends more memory on the queue to reduce stalls during a burst. A one-shot listing reserves no channel slots. Larger bursts can still overflow. The loss counter and reconciliation remain necessary.

### A save during the opening scan

A folder full of build products could take the entire byte budget before the next save. On Windows we opened this checkout including generated files, with roughly 97,000 observations in a single pass. One passive `--once` run took 197.2 s. After reusing directory metadata and checking the remaining budget before opening each file, a second took 2.6 s. The tree and the filesystem cache changed between runs. The first run captured 2,060 files and the second 1,924. The new length check can defer a duplicate before finding out it would fit.

For the live check, place a six-byte marker in an already visible directory. Start `halo --core --plain --query "name=target/marker.txt" .` with the marker at that path. Wait for `stats` to show the initial 448 MiB allowance in use and more than 10,000 unresolved paths, then replace the marker with 18 bytes. Time the write through receipt of its row in the pipe. Ask for `show target/marker.txt` and check the new contents before quitting. Use only a disposable marker.

Draining notifications between entries let five successive saves reach the pipe in **11.1, 9.7, 7.6, 2.9 and 6.1 ms** in five separate sessions. The opening scan was still running. The worker checks for queued edits about every 8 ms between entries. A long read, enumeration, a delayed notification or a busy reader can take longer. The [small-budget tests](inspect/worktree.rs) exercise admission and recovery without requiring a large directory.

## What fits in a nanosecond budget?

The [pool benchmark](core/bench.rs) runs in one thread on Windows. It uses 1,048,576 values in a single series, then 100,000 synthetic two-byte instructions in a fresh pool. Each column below gives the median of five runs. A window times several operations together and divides by the number of operations. The percentiles describe **window averages**. A single operation can take longer.

| Work | Window | Mean ns | p50 ns | p99 ns |
| --- | ---: | ---: | ---: | ---: |
| Generate a value | 256 | 0.92 | 0.78 | 1.17 |
| Generate and push to reserved u64 vector | 256 | 2.01 | 1.56 | 10.55 |
| Generate, stamp, index and publish | 256 | 61.73 | 60.55 | 167.19 |
| Publish prepared batch, per value | 1,024 | 11.04 | 10.16 | 20.70 |
| Read one of 256 nearby values | 256 | 9.19 | 8.59 | 14.84 |
| Read scattered values across the series | 256 | 116.97 | 114.84 | 179.69 |
| Count by indexed kind | 256 | 12.92 | 12.50 | 14.45 |
| Select 32 newest sample IDs | 64 | 36.31 | 35.94 | 40.62 |
| Publish an instruction and its link | 128 | 410.96 | 349.22 | 948.44 |
| Find instruction by its second byte's address | 128 | 70.38 | 63.28 | 167.19 |
| Get address from instruction ID | 128 | 5.11 | 4.69 | 8.59 |
| Select 32 instructions by mnemonic and ISA | 32 | 512.16 | 506.25 | 759.38 |
| Select 32 incoming links | 128 | 21.66 | 21.09 | 24.22 |

A full sum of the low-word column took 153.3 µs at p50 over 50 scans per run. Batching shares one timestamp across the entire call. Lookup timings exclude parsing, lock contention, printing and I/O. These loops do not measure the slowdown of an instrumented application.

The series declaration and its values occupied 32,537,600 bytes of columns, including the last mostly empty page. Four consecutive ID runs took 32 bytes of posting payload. Interleaving instructions with links changes the picture. The instruction workload used 6,221,824 column bytes, 1,795,866 posting bytes and 475,016 address index bytes. Its 200,000 repeated code bytes occupied 68,928 distinct bytes after block sharing. These counters exclude dictionary storage, index headers, spare vector capacity, allocator overhead and temporary buffers. They cannot predict process memory by themselves.

### One content index

The last two loops in [the benchmark](core/bench.rs) write 65,536 edits across 1,024 names. Each edit hashes 64 bytes and publishes a new head with its revision link. The first loop generates a fresh body every time. The second cycles through 2,048 bodies. We isolated these loops in two Windows release builds, alternated their order over 14 pairs and took the median of each measurement. Windows reported peak working set for each process. That includes the harness.

| Layout | Peak working set | Fresh body p50 / p99 ns | Reused body p50 / p99 ns |
| --- | ---: | ---: | ---: |
| Separate whole and block indexes | 46.75 MiB | 1,061 / 8,662 | 647 / 2,518 |
| One index, inline first block handle, digest check before comparing an older revision | 40.04 MiB | 818 / 8,456 | 537 / 2,624 |

The median and working set improved. Reused bodies took about 4% longer at p99 in this comparison. Both variants compare the actual bytes before sharing. The [tests](core/tests.rs) check pointer equality when a complete file also occurs as a block, in both arrival orders. They also check that exhausting the byte budget midway through a body publishes none of it.

### Drawing the terminal

The [frame test](inspect/screen/tests.rs) moves through 16 matches for `op=mov` in 128 small builds. A second case adds 100,000 files and moves through the expanded tree in strides of 7,919. Each case warms up for 100 frames and measures the next 2,000 at 113 × 26. The clock includes selection, layout and color output through Crossterm to memory. All cells and changed cells are separate runs. Finding differences has its own cost.

| Working set | Output | Windows p50 / p99 µs | Linux under WSL p50 / p99 µs |
| --- | --- | ---: | ---: |
| 16 matches | All cells | 89.60 / 165.00 | 113.64 / 235.78 |
| 16 matches | Changed cells | 82.50 / 170.40 | 78.17 / 194.05 |
| 100,000 files | All cells | 92.90 / 164.40 | 115.58 / 483.21 |
| 100,000 files | Changed cells | 88.20 / 173.00 | 89.43 / 367.17 |

Input wakes the terminal immediately. It samples publications and motion at about 30 Hz and sends changed cells. Use the plain pipe for an ordered stream.

In a separate Windows pseudoterminal check, we created 100 folders of 100 small Python files plus two entry points. Opening the last one with `--goto dir-99/z.py:5` took 107 ms to show the requested source while the scan continued. We sent alternating Down and Up keys at 113 × 26 with motion off. After ten warmups, the next 100 writes through the updated line number in the terminal parser measured 3.57 ms p50, 5.29 ms p95 and 5.50 ms p99. That excludes physical display refresh. Reading all 10,002 files took 92.3 s in this run, including a held edit and resume. The cost of opening fresh files varied considerably between runs.

With 802 files and a recorded counter run, the last store was visible after 108 ms. We selected another, still queued file with Ctrl+P. Its second line was on screen 319 ms after launch, with 56 files read. The whole scan took 3.24 s. These are individual observations on one machine.

## Page size

We rebuilt the same benchmark with only [`ROWS`](core/columns.rs) changed. The sweep used five runs of each size on Windows, varying run order. Each cell is the median of the corresponding percentile across runs. These runs preceded the table above, so compare sizes within this table.

| Rows | Scattered read p50 ns | Full scan p50 µs | Publish 1,024 values p99 ns/value | Select 32 instructions p99 ns/query |
| ---: | ---: | ---: | ---: | ---: |
| 128 | 55.08 | 225.4 | 64.16 | 503.12 |
| 256 | 58.59 | 176.9 | 52.34 | 484.38 |
| 512 | 59.77 | 118.7 | 28.91 | 481.25 |
| **1,024** | **61.33** | **109.5** | **23.83** | **421.88** |
| 2,048 | 61.72 | 107.4 | 38.96 | 484.38 |
| 4,096 | 59.77 | 106.5 | 52.34 | 621.88 |

At 1,024 rows the scans were close to the fastest and the two p99 measurements were lowest. Three one-byte tags, five four-byte words and one eight-byte timestamp take 31 KiB per full page. Each column starts on a 64-byte boundary with no inter-column padding here. Contiguous loops give the compiler room to vectorize. No hand-written SIMD or universal optimum is assumed.

## What should leave the live pool?

The [optional lab](lab/README.md) used generated values on Linux. It dropped the pool before reading its sealed pages. The raw pages stay alive through leases. The checks compare input addresses and decoded values.

| Operation | One local run |
| --- | --- |
| Build 256 Arrow batches over 262,143 values and check pointers | 86.27 µs |
| Direct filtered sum / cold DataFusion SQL plan and collection | 95.21 µs / 3.319 ms, both 7,125,312 |
| Vortex on repeated runs | 1,044,480 to 97,920 buffer bytes, 2.704 ms encode, 182.46 µs decode |
| Vortex on full-width xorshift32 | 1,044,480 to 1,044,480 buffer bytes, 2.935 ms encode, 20.86 µs decode |
| Copy one 4 KiB column into Zenoh shared memory | 536 ns |
| Publish, verify in a second process and acknowledge, 101 round trips | 353,275 ns p50, 649,242 ns p99 |

The Arrow and Vortex inputs borrowed the original column storage. SQL can allocate. Compression creates new buffers and the counts above exclude metadata. The mixed first page was skipped for compression. Zenoh reused the copied buffer, and the receiver checked for shared memory on every delivery. Connection setup is outside the timer. These results favor direct indexing for live inspection and testing a representation against its actual data before paying to encode or send it.

## Live and frozen queries

In a second pass on Windows x86-64, we rotated the starting executable (`a97b8e2`), this branch's portable build and a local CPU build through nine rounds. The feature binaries used the same Rust code and inputs. The table shows the median of each run's p50. The [benchmark](core/bench.rs) averages a window of operations before computing percentiles. At this scale, clocks, generated code, CPU frequency and competition for the cache can change the result. These figures describe throughput in a loop. They do not bound a single request.

| Work | Starting build | Portable | Local CPU |
| --- | ---: | ---: | ---: |
| Read one of 256 hot sample values | 7.81 ns | 1.95 ns | 2.34 ns |
| Read a sample scattered over 1,048,576 values | 108.59 ns | 38.67 ns | 33.20 ns |
| Count a pre-parsed `kind=sample` | 12.50 ns | 3.12 ns | 4.69 ns |
| First 32 matching sample IDs | 35.94 ns | 31.25 ns | 20.31 ns |
| First 32 IDs for `op=mov type=x86_64` | 515.62 ns | 346.88 ns | 231.25 ns |
| Publish one value within a 1,024-value batch | 10.64 ns | 9.67 ns | 10.25 ns |
| Resolve a program counter to an instruction | 64.06 ns | 56.25 ns | 53.12 ns |
| Sum one column across 1,048,577 rows | 157.9 µs | 122.6 µs | 47.2 µs |
| Add an instruction with its range link | 357.81 ns | 310.16 ns | 339.06 ns |

The first three rows use 256-operation windows. Sample ID windows contain 64 selections, filtered instruction windows 32 selections and instruction publication windows 128 operations. The portable build's median window p99 for the simple count was 5.47 ns per count. The full column sum times a complete pass. A separate held-reader run published 1,048,576 values in 1,024 commits while the reader did no work. The median wall times were 10.60 ns per value for capture and transfer, then 0.89 ns per value to index those long runs. Neither phase formats a terminal row.

Eight earlier interleaved rounds compared portable full and thin LTO. Full LTO trimmed the CLI from 2,960,896 to 2,889,728 bytes and reduced the measured PC lookup from 45.70 to 40.24 ns. Thin LTO returned the first 32 matching instructions in 218.75 ns against 346.88 ns with full LTO. We kept thin LTO, one codegen unit and optimization level 3. Keep unwinding available for cleanup. Use `cargo halo-native` for a local CLI. The native setting can help long scans and can cost time on other operations. Keep these artifacts out of a portable distribution.

### What does the frozen representation buy?

The first workload has one series and 1,048,576 unsigned 64-bit samples whose values fit in eight bits. The second is an image, 100,000 two-byte moves and their range links. Both count queries run on the encoded columns after verification. The sizes compare the 31 active bytes per live row with all ten encoded fields including the next-version marker. The total image also includes referenced payload blocks, strings, directories, address translations and checksum. This is a synthetic data comparison. Real source and binary payloads can dominate the total.

| Workload | Active columns | Encoded columns | Whole image | Encode | Verify and open | Count | First 32 IDs |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Samples | 32,505,887 B | 1,151,096 B | 1,159,460 B | 33.69 ms | 0.52 ms | 38.50 µs | 109.38 ns |
| Instructions | 6,200,031 B | 2,170,516 B | 2,241,291 B | 10.39 ms | 0.93 ms | 22.60 µs | 193.75 ns |

Encoding and opening use an in-memory byte vector. Sizes shown are from a representative run. Timestamp ranges can affect them. For the sample workload, recognizing two timestamps on a page cut the packed columns from 3,237,338 to 1,151,096 bytes. Recognizing alternating instruction and link rows lets a filtered count use a two-bit mask. Mixed pages fall back to scalar predicates. A duplicate in the other representation can still be worth retaining for a fast live query. Freezing a reader does not evict the live data.

### Measure the whole path

The 4,096-function build took 3.08 s to deliver completion on Windows and 1.46 s on Linux under WSL in one release run each. The 10,000-file burst finished with no lost hints or unresolved paths on either machine. Linux retried 28 reads. Total time including generating the files was 4.16 s on Windows and 0.59 s on Linux. Both systems used their own temporary filesystems. At that stage the 113 × 26 frame check rendered 2,000 frames to memory. Windows measured 17.60 µs p50 and 59.30 µs p99. Linux measured 18.24 µs p50 and 53.26 µs p99. The [explorer check](#drawing-the-terminal) now includes a large directory and different navigation tasks.

The [C reader](abi/README.md) found the same address for four equal blocks in a single mapping on native Windows x64, Linux x86-64 under WSL and Linux ARM64 under QEMU user emulation. Each process owns its own virtual addresses. A Windows capture reopened under Linux, and a Linux capture reopened under Windows with the recorded addresses and bits. The two processes in the peer test use a separate image from the mutable session. The test holds one cursor while three file versions arrive and verifies that another process cannot write the published image.

## Repeat the checks

From the repository root, with a Rust toolchain, Python, Clang and a linker available, run these separately. The ignored integration checks compile disposable C and Rust inputs and create 10,000 small temporary files. Use a local filesystem with enough free space. See the [lab prerequisites](lab/README.md) for the last command.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python halo/test_kernel.py
cargo build --release --locked
python -B halo/test_cli.py
cargo bench --locked --bench pool
cargo --config .cargo/native.toml bench --locked --bench pool --target-dir target/native
cargo test --release --locked --bin halo frame_budget -- --ignored --nocapture
cargo test --release --locked --test core_cli -- --include-ignored --nocapture --test-threads=1
cargo run --release --locked --manifest-path halo/lab/Cargo.toml -- --loopback
```

For a visual check, [follow one bit](CORE.md#follow-one-bit), hold the screen through a failed edit, then repeat with color disabled and a narrow terminal. The same old ID should still lead to the same bytes.
