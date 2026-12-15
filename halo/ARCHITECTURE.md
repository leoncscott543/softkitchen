# Halo architecture

[Softkitchen](../README.md) · [Software Singularity](README.md#software-singularity) · [Run the kernel](KERNEL.md) · [Native experiment](EXPERIMENT.md)

> A real-time source, data, and runtime singularity of software.

**Design direction, revision 2.** The law of continuity and the five layers guide implementation. This revision connects the first working build loop to the proposed model for incremental views.

**Implemented today.** The [Rust kernel](KERNEL.md) compiles one C file, replaces the product only after a successful build, runs it, and exits. The [smoke test](test_kernel.py) exercises this boundary. A failed compile leaves the previous binary intact. A bad run can still replace a good binary. The persistent daemon, viability checks, provenance store, and live queries below remain proposals.

## The law of continuity

> **From the first viable run onward, Halo must preserve a verified way to run the product again.** The product may evolve or return to an earlier viable version. A broken draft, failed build, or rejected candidate must never take away the last working version.

Halo exists before the product can run. It can index an incomplete draft, compile individual fragments, and supply simulated inputs where a dependency is missing. A viewport must distinguish those results from observations of the product itself.

**Birth** is the first time the actual binary passes the project's definition of a viable run. For a music editor, that might mean opening a score, playing a note, and saving a change. Halo records that first working version and takes responsibility for its recovery.

From then on, the product has a continuing identity. Each binary has its own digest. Each execution has its own run ID. The process can stop, the machine can restart, and the implementation can change without the product starting its history over.

## Five layers

| Layer | Responsibility |
| --- | --- |
| **1. Core** | Give products, artifacts, runs, and observations stable identities. Define how to express time, relationships, and evidence. |
| **2. Engine** | Run a persistent project daemon. Schedule builds, link what is ready, run candidates, and supervise transitions between working versions. |
| **3. Memory** | Maintain the indexed history shared by the engine and its readers. Use Arrow-compatible buffers for columnar data and specialized storage for live updates. |
| **4. View** | Let humans and agents inspect the same evidence. Use DataFusion for analytical queries and direct subscriptions for time-sensitive observations. |
| **5. Product** | The actual working binary that emerges from the Engine. This is the instrument you play. |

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

Suppose B upgrades a score to a format A cannot read, then crashes. Keeping A's binary alone would leave the musician stranded. Test the migration on a copy or preserve a compatible checkpoint before B touches the working score. Reverting code and restoring user data are separate decisions. Never silently discard newer work.

Continuity promises a way to run the product again. Resuming the exact live session requires additional checkpoint support. If a required external service disappears, Halo must identify the missing dependency and report that recovery is unverified.

## Incremental views

**State is what exists. Change is what we compute. History is what we preserve.**

Suppose a viewport asks how many grid positions disagree in the accepted build. We want to ask once and keep the answer current. A failed edit belongs in the build history, yet it should generate no change in that answer.

The proposal borrows [DBSP's incremental view maintenance model](https://arxiv.org/abs/2203.16684). Each logical step brings a batch of changes. The maintained answer after applying the output changes must equal a fresh evaluation of the query over the same input snapshot.

```text
inputs[t] = inputs[t-1] + delta_inputs[t]
view[t]   = view[t-1]   + delta_view[t]   = query(inputs[t])
```

For a fixed test suite, join the accepted version to its selected complete measurement. Keep the version in the result even when its measurement is missing. In the [jumping note experiment](EXPERIMENT.md), A uses a release bias of four and B uses three. The counts below come from the native experiment. The transitions are a proposed test sequence.

| Event | Change to the current view | Visible answer |
| --- | --- | --- |
| No accepted version | None | No product yet |
| A becomes viable | Add (A, unknown) | A, unmeasured |
| A finishes all 4,096 comparisons | Replace (A, unknown) with (A, 512) | A, 512 |
| The next draft fails to compile | None | A, 512 |
| B measures zero disagreements as a candidate | None | A, 512 |
| Promote B | Replace (A, 512) with (B, 0) | B, 0 |
| Revert to A | Replace (B, 0) with (A, 512) | A, 512 |

Publish a replacement as one logical step. In [DBSP's weighted collections](https://docs.rs/dbsp/latest/dbsp/tutorial/index.html), the old row carries weight `-1` and the new row `+1`. Retracting a row from the current answer leaves both measurements and the transition history intact. Zero means a complete suite found no disagreements. Missing or partial evidence must remain distinguishable from zero.

The **Engine** decides when a version becomes active and supplies that change to the circuit. **Memory** retains the evidence and can expose Arrow batches. **View** can use DataFusion for a fresh query, an incremental circuit for a standing question, or a direct subscription for one value. These are different access paths within the same five layers.

Before adopting the [Rust DBSP runtime](https://docs.rs/dbsp/), compare a maintained view against full recomputation after every step above. Measure update latency, retained memory, and downstream changes per input. A single edit can affect many results. A compact input delta alone gives no speed guarantee.

## Kernel design

The [jumping note](EXPERIMENT.md) gives the kernel a harder question than the hello fixture. **Why did the note jump from 96 to 104 when I lifted my finger?** The input stayed at tick 100. Can we explain that jump while a different build of the same code is live in the same process?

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

The grid example has one source file, two build recipes, two loaded images, and many calls. Treating any of those identities as interchangeable would give a convincing but wrong answer.

| Record | Identity and contents | Why it matters |
| --- | --- | --- |
| Product | Stable product ID and a history of accepted versions | A reversion changes the active version while preserving the product's lineage. |
| Accepted version | Artifact references, launch requirements, compatibility information, and viability evidence | Recovery needs the conditions under which the product worked. |
| Source snapshot | Immutable file contents and paths, including generated inputs | An unsaved edit can coexist with the source that shipped. |
| Build action | Invocation ID, input digests, toolchain, target, flags, relevant configuration, output digests | A change in `RELEASE_BIAS` changes behavior without touching the file. |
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

In the experiment, the same `0x1010` RVA and the same source line fit **both** builds. The association between the loaded image and its build is what distinguishes the two answers. If that association is missing, the query must say so.

### 3. Preserve transformations while they happen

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

For example, an editor and an agent could request the same gesture. Both should be able to distinguish these four statements even if their interfaces look completely different.

| Claim | How Halo would know |
| --- | --- |
| The two calls received 100 and returned 96 and 104. | Direct call observations, paired by a gesture ID. |
| The loaded build passed `-DRELEASE_BIAS=4`. | A captured build command linked to the loaded artifact. |
| The same input would return 96 with a bias of three. | A measured result from the comparison run, kept separate from the original. |
| The musician wanted the earlier beat. | Unknown unless the musician supplied that preference. |

### 5. Design memory around the work

Start with an in-memory, heterogeneous store. Use compact records where a producer appends one event at a time and typed column buffers where readers process many events together. Keep different schemas for calls, mappings, source spans, and relationships.

The low-latency design borrows a constraint from high-frequency trading. Keep allocation, symbol resolution, graph traversal, and disk I/O off the critical path. A probe should write a small record with preassigned IDs and return. *Real time* here means measured, bounded work at the probe and visible lag everywhere downstream. We have no hard deadline guarantee.

| Path | Candidate layout | Work it serves |
| --- | --- | --- |
| Capture | Preallocated, bounded ring per producer | Publish one small event without waiting for indexing or storage. |
| Live inspection | Recently published events plus a cursor | Expose a selected call before a full batch accumulates. |
| Analysis | Immutable record batches of typed vectors | Compare many results, filter columns, aggregate timings. |
| Traversal | Forward and reverse adjacency indexes, address interval indexes | Walk from a call to source and from a source edit to affected builds. |
| History | Content-addressed artifacts, sealed segments, checkpoints | Reopen retained evidence without keeping the entire project in RAM. |

For the note experiment, one analytical batch might look like this. The IDs are illustrative.

```text
  gesture_id     [  7,   7,   8,   8 ]
  image_id       [ 41,  41,  52,  52 ]
  operation      [  P,   R,   P,   R ]     P = preview, R = release
  input_tick     [100, 100, 100, 100 ]
  result_tick    [ 96, 104,  96,  96 ]
```

A point lookup should find gesture 7 without scanning the batch. A vectorized comparison should read only the necessary columns. Pair calls by run, gesture, and image identity, even if other threads interleave events. If a gesture produces many previews, record which preview was on screen at release. The order of adjacent rows is incidental.

**Publication.** The producer writes a complete record before publishing its sequence. A consumer drains it, feeds live subscribers, and seals batches by size or age. Publish each sealed batch with a consistent index version. Readers crossing the boundary between indexed and recent data use sequence numbers to prevent omissions or double counting.

**Overload.** On the normal observation path, the product must never wait for a slow reader. If the ring fills, count drops and expose the affected sequence range. If mapping history is lost, stop attributing affected addresses until a trustworthy mapping snapshot arrives. A separately selected recording mode may slow an isolated run to preserve evidence.

**Budget.** At a hypothetical 32 bytes per record and one million records per second, a 64 MB ring holds two seconds of undrained events before metadata. That is a sizing calculation. Actual capacity, latency, and probe cost need measurements. Budget live buffers, pinned history, indexes, and artifacts separately. Expiring telemetry must never evict the last recoverable version.

### 6. Let the twin diverge explicitly

Start with a function and captured inputs. Add memory, scheduling, files, or device state only when the question requires them. Every comparison gets its own run ID, parent bookmark, changed inputs, and list of dependencies that were captured, simulated, or omitted.

A viewport can inspect a recording, subscribe to live changes, or request an intervention if authorized. The first intervention should be **run this input against another build in isolation**. Avoid repeating external effects such as sending messages or writing to a live service. Capture only selected fields, with explicit retention and access rules.

Changing a running product is a later capability. It requires a compatible calling convention and state layout, a safe transition point, and a recovery plan. If those conditions are unknown, use a fresh instance.

### 7. Choose the stack by experiment

| Boundary | First candidate | Question to settle |
| --- | --- | --- |
| Kernel and adapters | Rust with a small versioned C ABI for native adapters | Can ownership, buffer lifetimes, and error handling stay explicit across languages? |
| Build lineage | C, Clang, LLVM IR, LLD, debug metadata | Which edges can we establish without a compiler fork? |
| Loaded code | Windows x64 PE/COFF for the current fixture, then Linux x86-64 ELF | Which identities and queries survive a different loader and binary format? |
| Second compiler | GCC on the same Linux fixture | Can the kernel keep its contract without depending on LLVM-specific IDs? |
| Batch analysis | [Arrow-compatible buffers](https://arrow.apache.org/docs/format/Columnar.html) and [DataFusion table providers](https://datafusion.apache.org/library-user-guide/custom-table-providers.html) | Where do conversion, indexing, and ownership costs show up? |
| Continuous views | DBSP-style incremental maintenance | For which queries does retained state earn its memory cost? |

A custom ISA, VM, language, or compiler fork becomes interesting when a specific experiment identifies a missing capability. The kernel should have a useful answer for a project we cannot recompile.

## What would prove the next stage?

First, link the [hello run](KERNEL.md#where-did-the-addition-go) to the exact source, compiler invocation, intermediate representation, and executable that produced it. A second invocation with the same flags is useful for comparison but cannot establish that lineage. Then use the two-image experiment to test the harder cases.

1. **Ingest the fixture.** Record both builds and their actual inputs. Resolve an observation at tick 100 back to the right definition even with both DLLs loaded. Navigate forward from that definition to the affected calls.
2. **Make the answer portable.** Reopen one bookmark from two clients. Rebuild the source and verify the old bookmark still yields the original evidence.
3. **Try to break attribution.** Remove debug data, reuse an address, delay an index, drop a mapping event, and interleave producers. Require explicit gaps or ambiguity wherever a link cannot be justified.
4. **Measure the observer.** Compare the native workload alone, capture enabled, capture plus indexing, and capture with a stalled reader. Hold the workload and machine configuration fixed. Report event rate, lost ranges, memory per retained event, application p50/p99 latency, time to first visible result, and indexing lag.
5. **Test continuity.** Accept A, break the build, restart Halo, and launch A from retained artifacts while the draft is still broken. Make B fail during a score migration and check that A still opens the original. Then promote a working B and revert to A. Verify that the product ID stayed constant, each launch received a new run ID, and both transitions remain visible.
6. **Return to the instrument.** Let someone select the jumping note and compare two versions without naming a DLL or reading assembly. Let them descend to the instruction and build evidence if they choose.

The test driver in the [experiment](EXPERIMENT.md) measures correctness only. A performance test needs a native workload long enough to separate observer cost from Python call overhead. No latency or throughput target is a measured result yet.
