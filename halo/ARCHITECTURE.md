# Halo architecture

[Softkitchen](../README.md) · [The Software Singularity](../SINGULARITY.md) · [Run the kernel](KERNEL.md)

> A real-time source, data, and runtime singularity of software.

**Design direction.** Halo should let a person and their agents work on the same living product. A person can start with something they feel while using it, follow the decisions that shaped it as far as the evidence allows, change one of those decisions and feel the difference. The architecture has to keep that whole journey connected while other work continues.

**Implemented today.** The [first kernel](KERNEL.md) builds and runs a single C file. The [terminal supervisor](RELEASE.md) watches the project, runs its toolchain and starts a fresh process after a successful build or syntax check. A failed check leaves a running process alone. An explicit `--exec` command skips that check. The [terminal tests](test_cli.py) cover this boundary.

[Halo Core](CORE.md) opens a directory as a live, in-memory data set. The terminal, watcher and optional compiler adapter share one pool. A person can bring their own builder or start from an empty folder. `--core` neither launches the product nor writes project history. The optional `--build` inspection compiles a temporary copy. Core and the ordinary supervisor have separate lifetimes.

### The project document

An attachment shared with an agent can sit beside the source. The [watcher](supervisor/watch.rs) skips `.codex-attachments` at every depth. Core and the [snapshot writer](document.rs) exclude that name too, including changes of case. Reading an older document keeps its original path rules so a new exclusion cannot lock someone out of a saved project. An upgrade leaves every byte of earlier history in place.

The executable supplies the engine. A [`.halo` document](document.rs) carries the project's identity and editable history between sessions. On the first successful launch in automatic watch mode, Halo creates a local [redb store](store.rs) with a random 128-bit project ID. One transaction adds a revision, its relative path index and any new SHA-256-addressed file bodies. Unchanged files share storage. Consecutive identical snapshots with the same outcome reuse a revision. A later failed check can preserve the draft and leave the previous process running.

Each revision records a wall-clock timestamp and whether the launch succeeded. This is evidence of what the supervisor saw. The file snapshot precedes compilation, and a process can fail after it starts. The document cannot yet prove which bytes the compiler consumed, restore process memory or certify a viable version.

When the source is present, the working files take precedence. Open a document in an empty folder to recreate its latest snapshot. Use `--restore` with a new directory and a revision number to recover an earlier draft without running it. Core can query a live session. Persistent queries across sessions, viability checks, rollback after activation and the persistent daemon remain proposals.

## The law of continuity

> **From the first viable run onward, Halo must preserve a verified way to run the product again.** The product may evolve or return to an earlier viable version. A broken draft, failed build, or rejected candidate must never take away the last working version.

Halo exists before the product can run. It can index an incomplete draft, compile individual fragments, and supply simulated inputs where a dependency is missing. A viewport must distinguish those results from observations of the product itself.

**Birth** is the first time the actual binary passes the project's definition of a viable run. For an editor, that might mean opening a project, saving an edit and reading it back. Halo records that first working version and takes responsibility for its recovery.

From then on, the product has a continuing identity. Each binary has its own digest. Each execution has its own run ID. The process can stop, the machine can restart, and the implementation can change without the product starting its history over.

### Replacing Halo itself

A transfer can stop after writing part of a document. Halo v1 uses 4 KiB pages. Before [opening a store](store.rs), Halo locks the same file it inspected and checks its length against the page counts in the first 32 bytes. A short copy gets a new-copy instruction before restore creates a destination. The check follows the [redb 2.6 header](https://github.com/cberner/redb/blob/v2.6.3/src/tree_store/page_store/header.rs) and [region layout](https://github.com/cberner/redb/blob/v2.6.3/src/tree_store/page_store/layout.rs). Revisit it when changing storage formats. A complete length alone says nothing about the contents. Revision and file hashes still matter.

A person can try a new Halo and keep the version that worked for them. [Delivery](../CONTRIBUTING.md#what-reaches-a-release) gives each release a new version, a source commit and a digest. The platform tests exercise the assembled file before it leaves the draft. A second download checks the published bytes against the same build. Keep the earlier version available and fix regressions in a new release.

The checks exercise the examples and recovery paths in this repository. They cannot promise an older binary will understand a newer document. Keep a copy of the document before changing versions. Continuing a running process across a Halo upgrade remains an open problem.

## Five layers

| Layer | Responsibility |
| --- | --- |
| **1. Core** | Give products, artifacts, runs, and observations stable identities. Define how to express time, relationships, and evidence. |
| **2. Engine** | Run a persistent project daemon. Schedule builds, link what is ready, run candidates, and supervise transitions between working versions. |
| **3. Memory** | Maintain the indexed history shared by the engine and its readers. Use Arrow-compatible buffers for columnar data and specialized storage for live updates. |
| **4. View** | Let humans and agents inspect the same evidence. Use DataFusion for analytical queries and direct subscriptions for time-sensitive observations. |
| **5. Product** | The actual working binary that emerges from the Engine. |

The fifth layer sits **inside** the other four. Halo surrounds the product across time, including the intervals when no process is running. A hook inside the binary is one point of contact. Halo can also work alongside it through a companion process and outside it through the build system, retained artifacts, and history.

## How a product evolves

```text
Draft          A           broken edit       B                 B
Engine         verify A    build fails       verify B          restore A
Product        A --------------------------- B --------------- A
History        birth       failure           promotion         reversion
```

- **Build separately.** A successful build creates a candidate. The accepted version remains available while the candidate is tested.
- **Promote deliberately.** Change the accepted version only after the candidate passes its viability checks and activation succeeds. Keep the previous executable, required dependencies, configuration, and compatible data recoverable throughout the transition.
- **Revert without erasing.** Selecting a retained version adds a new event to the same history. In the example above, A is running again while the editor still contains B.

Suppose B upgrades a project to a format A cannot read, then crashes. Keeping A's binary alone would leave the project inaccessible. Test the migration on a copy or preserve a compatible checkpoint before B touches the original. Reverting code and restoring user data are separate decisions. Never silently discard newer work.

Continuity promises a way to run the product again. Resuming the exact live session requires additional checkpoint support. If a required external service disappears, Halo must identify the missing dependency and report that recovery is unverified.

## Incremental views

**State is what exists. Change is what we compute. History is what we preserve.**

Someone using A should be able to keep their place while an agent works on B. A failed build changes the agent's diagnostics and the project history. The answer to “What am I using?” stays the same.

The proposal borrows [DBSP's incremental view maintenance model](https://arxiv.org/abs/2203.16684). Each logical step brings a batch of changes. The maintained answer after applying the output changes must equal a fresh evaluation of the query over the same input snapshot.

```text
inputs[t] = inputs[t-1] + delta_inputs[t]
view[t]   = view[t-1]   + delta_view[t]   = query(inputs[t])
```

When B becomes active, publish the change of version and its associated evidence in one logical step. Missing or partial measurements stay visible as such. A zero count requires a complete measurement over the stated scope. In [DBSP's weighted collections](https://docs.rs/dbsp/latest/dbsp/tutorial/index.html), the old row carries weight `-1` and the new row `+1`. Retracting A from the current answer leaves its history intact.

The **Engine** decides when a version becomes active and supplies that change to the circuit. **Memory** retains the evidence and can expose Arrow batches. **View** can use DataFusion for a fresh query, an incremental circuit for a standing question, or a direct subscription for one value. These are different access paths within the same five layers.

The cost of maintaining a view depends on update latency, retained memory and the number of answers a single edit can change. The [Rust DBSP runtime](https://docs.rs/dbsp/) is one candidate.

## Kernel design

**What connects the experience under my hands to the software that made it happen?** The kernel needs to preserve that connection in both directions, even after the source has changed and a different version is running.

### 1. Put the boundary at the loaded code

The proposed kernel runs in user space. A build adapter knows how a compiler and linker produced an image. A runtime adapter knows where that image was loaded and which observations belong to it. Their shared reference is a particular piece of code, in a particular image, during a particular lifetime.

```text
  source + dependencies + build inputs             running product
                  |                                      |
         compiler and linker                   loader and bounded probes
                  |                                      |
       artifacts and transformations          mappings and observations
                  |                                      |
                  +------------------+-------------------+
                                     |
                         Halo's indexed history
                                     |
                        queries and subscriptions
                                     |
                  editor / terminal / profiler / agent
```

A separate control path handles actions such as enabling a probe or running an isolated comparison. Reading history grants no authority to change the product.

An adapter can start with opaque build inputs and outputs. A richer adapter can expose language types, compiler passes, object layouts, or individual calls. Every adapter declares its supported operations, capture granularity, and omissions. An agent can write a new adapter. It earns each capability by passing the same fixtures as a handwritten one.

### 2. Give each kind of identity its own lifetime

One source file can contribute to many builds. One binary can be loaded many times. Each call has its own place in the history of a run.

| Record | Identity and contents | Why it matters |
| --- | --- | --- |
| Product | Stable product ID and a history of accepted versions | A reversion changes the active version while preserving the product's lineage. |
| Accepted version | Artifact references, launch requirements, compatibility information, and viability evidence | Recovery needs the conditions under which the product worked. |
| Source snapshot | Immutable file contents and paths, including generated inputs | An unsaved edit can coexist with the source that shipped. |
| Build action | Invocation ID, input digests, toolchain, target, flags, relevant configuration, output digests | A compiler option can change behavior while the source stays the same. |
| Artifact | Digest of the actual bytes, format, size | Identical bytes can be shared across distinct build histories. |
| Code range | Artifact ID, coordinate system, half-open interval `[start, end)` | File offsets, section offsets, and image-relative addresses have different meanings. |
| Mapping | Address-space instance, load generation, address range, image reference, validity interval | An unload can free the same address for unrelated code. |
| Observation | Run, producer, sequence number, clock reading, mapping reference, event kind, payload | Two calls to the same function remain distinguishable. |
| Relationship | Typed endpoints, supporting evidence, scope and validity | A debug location and a causal dependency make different claims. |

A **buffer** holds bytes. An **entity ID** survives movement between buffers. A **relationship** says how two entities are connected. Storage addresses never serve as durable entity IDs.

For the first native adapter, resolve a call in this order.

1. Locate the event in its run and producer stream. Use its mapping generation, or resolve a unique mapping valid at that moment.
2. Convert the observed address to the coordinate system of that image. On Windows, an image RVA is the loaded address minus the image base.
3. Look up code ranges and matching debug information for that exact artifact. Keep every supported source candidate, including inlined callers.
4. Follow the recorded build action to its inputs. If several invocations produced the same bytes and the launch record cannot distinguish them, keep the ambiguity.

Two builds can share a source location and an image-relative address. If the link from the loaded image to its build is missing, the query must say so.

### 3. Preserve transformations while they happen

The first [inspection adapter](inspect/capture/mod.rs) takes leases on a single prefix of the worktree. A compiler can finish reading those bytes while the next edit arrives. For C, the emitted IR feeds the object step and the objects feed the linker. Rust emits sibling artifacts in one invocation. A dependency declaration supports a different claim from a recorded compiler argument. Neither proves that all external inputs were captured.

For an independent builder, we see new file bytes. [Native arrivals](inspect/capture/native.rs) can acquire section, symbol and instruction views. We do not infer a producing command from their location or a matching source filename. Correspondence with a source line requires stronger evidence. The first adapter uses LLVM metadata and linked DWARF against its own staged files. Static decoding says nothing about which path ran.

A compiler can inline a call, split a function, merge equivalent operations, or eliminate a value. Store many-to-many relationships. A transformation may consume several inputs, produce several outputs, or record that it removed an operation entirely.

```text
  source span + macro definition
              |  expanded into
          expression
              |  lowered to
         IR operations
              |  transformed by a pass
       optimized operations
              |  emitted into
          object range
              |  placed by the linker
           image range
              |  mapped during a load
         live code range
              |  observed at a call boundary
           call result
```

Each connection needs its own evidence. A compiler report can establish a transformation. A debug table can associate an address with a source span. A call probe can establish a returned value. An agent's explanation is an inference with links to its supporting records. A replay is evidence about a separate run.

[LLVM's pass inspection tools](https://llvm.org/docs/DebuggingLLVM.html) and [debug metadata](https://llvm.org/docs/SourceLevelDebugging.html) are useful starting points. Two IR dumps can show that an operation disappeared. The dumps alone may leave its exact ancestry unknown.

The ambition is **100% provenance within an explicit capture contract**. Define the expected transitions before the run. Report how many have direct evidence, how many are inferred, and how many are missing. A contract covering three build commands says nothing about the individual optimization passes inside them. An unknown denominator stays unknown.

### 4. Keep time and cause separate

A live viewport needs to distinguish the draft being edited, the build being examined, the execution that produced the evidence, and the point through which Halo has indexed it.

- **Order within a stream** comes from a producer sequence number. A missing range is visible.
- **Elapsed time** comes from a named clock. Comparing clocks requires a known relationship and an uncertainty bound.
- **Causality** comes from an explicit dependency, call, data transfer, or synchronization record. Nearby timestamps alone are insufficient.
- **Freshness** comes from the last published position of each relevant stream. A delayed index must expose its lag.

A bookmark binds a query to a run, artifact references, and stream positions. A person and an agent can open the same bookmark while live data continues to arrive. If the backing evidence expires, the bookmark reports what is gone. It never silently switches to the newest build.

A trace can show what a person did. An agent can suggest why. When a person chooses to record what they wanted, keep their words alongside the moment they refer to and distinguish them from the agent's interpretation. Leave room for them to change their mind.

### 5. Design memory around the work

**Cache locality comes first in every low-level decision in Halo.** Start with the question someone is asking and trace the bytes needed to answer it. Put frequently used fields together, keep unrelated bytes out of that path and preserve the same identities across storage layouts. This applies to receiving an edit, building indexes, following a connection, analyzing a column, drawing a frame and handing data to another process.

The [first data wrapper](core/lib.rs) grows with the project. The mutable part includes the current state of every path and the indexes into history. Each published observation has a stable session ID. The underlying bytes can serve many revisions, slices and interpretations. The [same index](core/bytes.rs) resolves a whole file and a block inside another file, even when they arrive in the opposite order. One counter tracks all recorded gaps and another tracks paths whose latest observation is still missing. A reader can keep a position in the stream without stopping capture. Capture and its live reader share Rust storage. The first implementation indexes build evidence and static instructions. Execution remains a separate question.

The first array of structures of arrays uses 1,024-row [pages](core/columns.rs) with 64-byte column alignment. The [page sweep](MEASUREMENTS.md#page-size) found different winners for scattered reads, scans and publishing a batch. We chose 31 KiB pages to balance the three. A small inline run and a Roaring tail adapt to the density of an index. A [64-bit mask](core/code.rs) marks instruction starts in a local window. Indexes can change representation without changing a published ID.

The [capture side](core/live.rs) owns the next unwritten cell. It sends a reader immutable page prefixes, including the active page, and handles to new dictionary entries, bodies and address translations. Each handoff fixes an upper bound. Only the original page handle can append past it. No writer may ever edit a published cell. A reader builds its own query indexes and advances when ready. A stalled terminal can retain pending handles up to the session limit. No terminal lock, acknowledgement or file output sits on the capture path.

Writers still serialize publication. The builder resolves the files of a single revision one at a time, releasing the lock between them. A separate decoder accepts two pending external objects. If busy, preserve the file and attach a coverage gap. Neither compiler I/O nor disassembly belongs in a directory callback. Scheduling, memory pressure and competing writer transactions still affect latency.

A held frame fixes a publication boundary while the header keeps showing the current state. The pipe advances a cursor and can fall behind. The [watcher](inspect/worktree.rs) keeps room for 16,384 notifications while processing up to 1,024 at a time. These [two limits](MEASUREMENTS.md#how-much-room-should-a-burst-get) serve different purposes. One absorbs a burst. The other keeps the working set small. On loss, record a gap and reread admitted files even when their metadata matches. Total rows and unique payloads have explicit limits. Automatic persistence, eviction and continuous interprocess updates remain open.

A [source query](core/query.rs) orders matches by the ID of the instruction, field or operation even if its evidence arrived later. Index one origin per line spelling. For a historical cut, check the first direct correspondence before including that origin. A held frame and a streamed line must agree on what was known then. Consecutive indexes intersect as intervals. The byte aggregate scans kinds and lengths and reads endpoint times for each dense page. Sparse selections follow the shortest posting list.

[Freeze a reader](core/frozen/README.md) when someone asks to keep a moment or inspect it from another process. Preserve the dictionary, block references, all prior revisions, source witnesses and address translations. Choose one physical encoding per column and page. A constant costs a descriptor. A run of consecutive IDs needs only its start. Other values use unsigned differences from the minimum with bounded scalar lookup. The same filters apply to the compressed data in place. The reader can always reach the original payload bytes. General-purpose compression of those bytes would require paying a decode cost to follow a single ID.

A local [peer](inspect/archive/share.rs) gets a read-only image. Linux requires [kernel seals](https://man7.org/linux/man-pages/man2/F_ADD_SEALS.2const.html) against writing, growth and truncation. Windows excludes existing and subsequent writers using [file sharing modes](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew). When immutability cannot be guaranteed, own a single private input buffer. The writer never waits for a peer acknowledgement. A peer receives an explicit point in history. Another publication is needed for another point.

The [C interface](abi/README.md) gives a caller a small reader over the caller's own immutable image. Rows expose borrowed names and types, and a chunk lookup returns the actual payload pointer. The library can be built separately with Zigbuild for a specific ABI. The CLI keeps a portable baseline with thin link-time optimization. A host-specific build has a separate output directory so a local CPU experiment cannot replace a distributable binary.

Make room for the next save. The [opening scan](MEASUREMENTS.md#a-save-during-the-opening-scan) of a live or build session holds back one eighth of the byte budget, up to 64 MiB. It checks file lengths before reading. A file that may not fit becomes a named gap. A changed stamp or direct notification can promote it. A blanket retry preserves the reserve. During a scan, service pending edits between entries and keep a newer observation ahead of stale directory metadata.

The [column lab](lab/README.md) tests Arrow and DataFusion on leased pages, Vortex on immutable columns and Zenoh with a local peer. Only generated samples cross that boundary. It is a separate executable so a directory can open without any of these services. A peer must never be necessary to read a local ID.

#### Navigate one observation

Use the reader's in-memory indexes for the [explorer and the pipe](CORE.md#explore-a-project). They already answer which version was present, who refers to a record and which claims had arrived. Keeping a second database in sync would add a second place to resolve those questions. The terminal keeps its own directory order, folds, history and selection. It indexes line breaks as a file comes into view. A Tokio loop gives input a turn between batches of publications. Capture continues while a person studies a held prefix.

An [opening scan](inspect/worktree/opening.rs) can see names far sooner than it can read contents. The watcher can publish the name as a directory entry. The terminal can request an earlier read with its row number. The watcher accepts only IDs it already queued. It checks the parent and the file again. This costs one extra row per queued file and four bytes per ID in the temporary queue. The reader can stay on that first observation while the file arrives, changes or disappears.

Start with a file **occurrence**. Walk to its line range through the parent claim and follow the correspondence to the instruction or operation. Two files can have identical bytes. Two builds can cite the same line number. Neither establishes that the observations belong together. Let a person inspect the claim, its scope and both ends. If no witness exists, keep the source bytes in view. Identify field encodings separately from bytes found in a file or instruction.

The [counter example](CORE.md#watch-a-line-execute) uses an explicit, separate CPython recorder. It runs trusted code and reports opcode visits before dispatch, with selected integer inputs and outputs. Each report belongs to one declared run. Bind the source once when ingesting the first log byte by filename and digest. Preserve missing coverage as a gap. A later edit cannot inherit those visits. Replay follows a unique `Precedes` claim in the same run within the held prefix. Its reading speed is independent of capture. A static decode still says nothing about whether a processor executed an instruction. General native tracing, a live cross-process subscription and complete data dependencies remain open.

#### Plan for larger workloads

Start with an in-memory, heterogeneous store. Use compact records where a producer appends one event at a time and typed column buffers where readers process many events together. Keep different schemas for calls, mappings, source spans, and relationships.

The low-latency design borrows a constraint from high-frequency trading. Keep allocation, symbol resolution, graph traversal, and disk I/O off the critical path. A probe should write a small record with preassigned IDs and return. *Real time* here means measured, bounded work at the probe and visible lag everywhere downstream. We have no hard deadline guarantee.

| Path | Candidate layout | Work it serves |
| --- | --- | --- |
| Capture | Preallocated, bounded ring per producer | Publish one small event without waiting for indexing or storage. |
| Live inspection | Recently published events plus a cursor | Expose a selected call before a full batch accumulates. |
| Analysis | Immutable record batches of typed vectors | Compare many results, filter columns, aggregate timings. |
| Traversal | Forward and reverse adjacency indexes, address interval indexes | Walk from a call to source and from a source edit to affected builds. |
| History | Content-addressed artifacts, sealed segments, checkpoints | Reopen retained evidence without keeping the entire project in RAM. |

An index should take a person straight to a single observation. An agent comparing many observations should be able to read only the columns it needs. Both rely on the same explicit relationships, even when events from different producers arrive interleaved.

**Publication.** The producer writes a complete record before publishing its sequence. A consumer drains it, feeds live subscribers, and seals batches by size or age. Publish each sealed batch with a consistent index version. Readers crossing the boundary between indexed and recent data use sequence numbers to prevent omissions or double counting.

**Overload.** On the normal observation path, the product must never wait for a slow reader. If the ring fills, count drops and expose the affected sequence range. If mapping history is lost, stop attributing affected addresses until a trustworthy mapping snapshot arrives. A separately selected recording mode may slow an isolated run to preserve evidence.

**Budget.** At a hypothetical 32 bytes per record and one million records per second, a 64 MB ring holds two seconds of undrained events before metadata. That is a sizing calculation. Actual capacity, latency, and probe cost need measurements. Budget live buffers, pinned history, indexes, and artifacts separately. Expiring telemetry must never evict the last recoverable version.

#### Measure the cost of observation from the first prototype

**Design commitment.** Treat the time and memory Halo takes from the product as part of the design. Run the same workload with observation off, with capture alone and with indexing enabled. Report product slowdown, time per event, bytes per stored relationship, delay until a query can see the event, and any lost records. A faster trace that quietly drops half the events fails this comparison.

Consider one instruction executed a million times. Preserve a million distinct observations if the capture contract calls for them. Store the evidence linking that code range to its source once per applicable build. Let the observations refer to it through the correct mapping and generation. Reusing an address after an unload must never connect a new event to the previous occupant.

**First experiment.** The [measurements](MEASUREMENTS.md) separate generation, buffering, indexed publication, lookup, frame construction and delivery. Uncompressed aligned columns keep the live path simple. On the same sealed column layout, [Vortex](https://docs.vortex.dev/concepts/arrays) reduced repeated runs to about a tenth of the input bytes but gained nothing on full-width generated words. Keep compression off the writer's path. A logical ID must survive moving or re-encoding its data. A retention policy, the cost of serving an indexed lookup after compression, and the effect of observation on a running product remain open.

### 6. Let the twin diverge explicitly

Start with a function and captured inputs. Add memory, scheduling, files, or device state only when the question requires them. Every comparison gets its own run ID, parent bookmark, changed inputs, and list of dependencies that were captured, simulated, or omitted.

A viewport can inspect a recording, subscribe to live changes, or request an intervention if authorized. The first intervention should be **run this input against another build in isolation**. Avoid repeating external effects such as sending messages or writing to a live service. Capture only selected fields, with explicit retention and access rules.

Changing a running product is a later capability. It requires a compatible calling convention and state layout, a safe transition point, and a recovery plan. If those conditions are unknown, use a fresh instance.

### 7. Keep the implementation choices open

| Boundary | First candidate | Question to settle |
| --- | --- | --- |
| Kernel and adapters | Rust with a small versioned C ABI for native adapters | Can ownership, buffer lifetimes, and error handling stay explicit across languages? |
| Build lineage | C, Clang, LLVM IR, LLD, debug metadata | Which edges can we establish without a compiler fork? |
| Loaded code | Windows x64 PE/COFF and Linux x86-64 ELF | Which identities and queries survive a different loader and binary format? |
| Second compiler | GCC on Linux | Can the kernel keep its contract without depending on LLVM-specific IDs? |
| Batch analysis | [Arrow-compatible buffers](https://arrow.apache.org/docs/format/Columnar.html) and [DataFusion table providers](https://datafusion.apache.org/library-user-guide/custom-table-providers.html) | Where do conversion, indexing, and ownership costs show up? |
| Continuous views | DBSP-style incremental maintenance | For which queries does retained state earn its memory cost? |

A custom ISA, VM, language, or compiler fork becomes interesting when we can name a capability it would give the person making the software. The kernel should also have a useful answer for a project we cannot recompile.

## What the architecture owes the person making the product

- **A shared point of reference.** When I say “this,” my agents and I should be able to return to the same moment, even after the product has moved on.
- **A choice of depth.** I should be able to follow a decision from the interface through source, compiler, binary and machine instructions, see where the evidence runs out, and return to the work without losing my place.
- **A hand in the work.** I can change a decision myself or work on it with an agent. Either way I want to experience the result in the product, keep what works and have a way back.
