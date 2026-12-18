# Read a Halo image from C

Keep the input mapping alive. Open it once. Ask for a row, then follow its chunks. Each pointer into the image has an explicit length. The [Rust adapter](lib.rs) owns a small reader handle. The caller owns the bytes. The [header](halo.h) is the entire interface.

```c
halo_view *v = halo_open((halo_span){mapped_bytes, mapped_length});
if (v) {
    halo_totals files;
    if (halo_measure(v, (halo_span){(const uint8_t *)"file", 4}, &files))
        printf("%llu files in history\n", (unsigned long long)files.rows);
    halo_close(v);
}
```

`halo_row` accepts a one-based record number. A zero body means there is no payload. A nonzero body can have length zero. Names and types borrow UTF-8 bytes from the image. Kind strings are static. `halo_chunk` accepts an offset relative to this row and returns the bytes up to the next block or end of range. Never concatenate a file just to inspect one byte. Stop when the offset reaches the row length. `halo_measure` accepts an exact kind or a zero-length span for all rows. It sums the lengths of overlapping views independently.

The input must be readable, immutable and safe from truncation until the last reader finishes. Use a trusted private mapping with no other writers, a sealed file or an owned buffer. The checksum detects accidental damage when opening. No read may race with close. Pass only valid pointers with the alignments in the header. A failed lookup leaves output unchanged. Release the handle before unmapping the input. See [the format](../core/frozen/README.md) for the limits of a saved observation.

## Build and check

From the repository root with cargo-zigbuild 0.25.0, Zig 0.15.2 and the Rust target installed, run `bash halo/abi/check.sh` on x86-64 Linux. The script uses an explicit target so Zig performs the C ABI link. It builds the CLI, the optional shared library and an optimized C11 reader. The reader checks that four repeated 64 KiB blocks in two files resolve to a single address in its own read-only mapping. It checks truncation, missing IDs, partial reads and invalid kinds. The ordinary CLI build has no dependency on Zig.

To build just the library for another installed target, for example Linux ARM64, run the following.

```sh
cargo zigbuild --locked --release --target aarch64-unknown-linux-gnu.2.28 --features c-abi --example halo_abi
```

For Windows x64, use the stable DLL name in [halo.def](halo.def). The import library Cargo emits for an example can refer to a build-specific name. From a Linux host with the Windows GNU Rust target installed, run the following commands.

```sh
cargo zigbuild --locked --release --target x86_64-pc-windows-gnu --features c-abi --example halo_abi
out="${CARGO_TARGET_DIR:-target}/x86_64-pc-windows-gnu/release/examples"
zig dlltool -m i386:x86-64 -d halo/abi/halo.def -l "$out/halo.lib"
zig cc -target x86_64-windows-gnu -O3 -std=c11 -Wall -Wextra -Werror halo/abi/check.c "$out/halo.lib" -o "$out/check.exe"
```

Keep `halo_abi.dll` beside the consumer. Run `check.exe` on Windows with the path to an image containing the two-file fixture from [check.sh](check.sh). Linux uses a shared object. Distribute a library only with its matching header. The example library is built on request and is separate from the portable CLI downloads.

The [CI tool pins](tools.txt) cover Linux x86-64 host wheels. Compiler inspection still uses the selected toolchain so the observed LLVM IR and debug data describe that build.
