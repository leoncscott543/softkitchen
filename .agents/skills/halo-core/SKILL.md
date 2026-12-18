---
name: halo-core
description: Extend, measure or debug the Softkitchen Halo data pool, its live worktree and compiler inputs, and its terminal queries.
---

Review [the ten questions](../../../AGENTS.md#before-every-task) before starting or resuming. Read the latest [journal entry](../../../JOURNAL.md) and the [memory design](../../../halo/ARCHITECTURE.md#5-design-memory-around-the-work).

Start with a real edit and the query that ought to see it. Keep the older ID in hand. The [pool](../../../halo/core/lib.rs) publishes immutable occurrences and mutable heads. A role, scope and witness belong to a claim. Look up the same claim ID in both directions. Compare the indexed answer with a fresh scan at the same watermark.

Treat cache locality as the first low-level question at every stage. Measure the working set for an edit, one lookup, a scan and a frame. Separate CPU time from delivery through a filesystem, terminal or peer. Exercise identical content at different paths, a changed value, a failed update and an undo. Check the origin of a byte before attributing it to a tool. [The canon](../../../canon/connections.txt) distinguishes membership, correspondence and use.

Open `cargo run --locked -- --core .` on a small mixed folder first. The ordinary observer accepts new native files with unknown build history. Preserve that uncertainty. Verify that a recovered path leaves `kind=gap head` while its earlier gap remains visible. For compiler metadata, test both a real direct call and a lookalike inside a string. Follow a field to its own staged line and check the reverse claim. Run `cargo run --release --locked -- --core --build --query "kind=instruction" halo/fixtures/dinner` for [the one-bit check](../../../halo/CORE.md#follow-one-bit). Pin, break, recover, follow a source link, compare the byte and undo. Distinguish object section offsets, linked image addresses and live addresses. This build never runs the product.

Run `cargo test --locked` and `python halo/test_kernel.py` from the project root. [Measurements](../../../halo/MEASUREMENTS.md) also give the compiler, burst, frame and pool checks. Separate times per batch and per operation. Count dictionary, posting and address payloads separately. Retest full pages against the active tail when changing page size. When tuning the watcher, vary [queue size and batch size](../../../halo/MEASUREMENTS.md#how-much-room-should-a-burst-get) independently. Count lost hints and unresolved paths even if every final file arrives. Keep the [adapter lab](../../../halo/lab/README.md) opt-in and its input synthetic. Keep new observations local and update the guide and this skill when the entry points or evidence boundaries change. Review Rams again before handback.
