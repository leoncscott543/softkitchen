# Sealed columns

[Halo Core](../CORE.md) · [Measurements](../MEASUREMENTS.md) · [Code](src/main.rs)

What can a second reader do with the exact bytes we already have?

This optional Rust package has its own lockfile and toolchain requirement. The ordinary terminal does not build it. Use Rust 1.95 or later, a C toolchain and libclang. The checked configuration is Linux x86-64. The dependency graph is much larger than the terminal's.

After a change to the parent package version, refresh the local path entry with `cargo metadata --format-version 1 --filter-platform x86_64-unknown-linux-gnu --manifest-path halo/lab/Cargo.toml` on Linux. Review the lockfile diff before running with `--locked`.

```sh
cargo run --release --locked --manifest-path halo/lab/Cargo.toml
cargo run --release --locked --manifest-path halo/lab/Cargo.toml -- --loopback
```

Both runs generate samples in memory. No project directory is accepted. The first command has no peer. The second opens an ephemeral TCP listener on IPv4 loopback, disables multicast and gossip discovery, starts one copy of itself as the reader, checks each delivery and exits.

1. Put one series declaration and 262,143 generated values in a real pool. Seal each page. A strong owner exposes its aligned low-word column through `bytes::Bytes`. Drop the pool.
2. Wrap the same addresses in [Arrow](https://arrow.apache.org/docs/format/Columnar.html) arrays. Offset the mixed first page by one word. Check pointer equality for every input. Register an in-memory table with [DataFusion](https://datafusion.apache.org/) and compare a filtered SQL sum with a direct Rust scan and an independently generated answer.
3. Give the remaining homogeneous pages to [Vortex](https://docs.vortex.dev/concepts/arrays). Check the input address, compress each array and verify every decoded byte. Compare a repetitive signal with full-width xorshift32 output. Sizes are in-memory array buffer counts. They exclude the dictionary, page owners, allocations, file metadata and retained raw pages.
4. With `--loopback`, copy one generated column once into an explicit [Zenoh shared-memory buffer](https://zenoh.io/blog/2026-08-17-zenoh-1.10/). Reuse that immutable buffer 101 times. A [separate process](src/peer.rs) requires a shared-memory payload, compares all bytes and sends an acknowledgement. An ordinary transport fallback fails this check. The timing includes scheduling, verification and the return message. Neither discovery nor connection setup belongs in that interval.

The input checks establish aliasing only at the named boundaries. SQL can allocate intermediate arrays. Compression creates a different representation. A 4 KiB view can keep a whole 31 KiB page alive. Releasing old storage safely while people still hold views is a separate design question.
