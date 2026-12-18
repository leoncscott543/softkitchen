# Halo Core image v1

[Save one moment](../../CORE.md#save-one-moment) to a private `.core.halo` file. Open an immutable byte slice with `Frozen::open`. A query borrows the slice for its lifetime. The live reader retains its own postings. Frozen readers resolve names with a sorted dictionary and inspect column descriptors before looking at individual values.

```rust
let mut image = Vec::new();
pool.freeze_at(cut, &mut image)?;
let view = halo_core::Frozen::open(&image)?;
let query = halo_core::Query::parse("source=main.c:4 kind=instruction")?;
assert_eq!(view.count(&query), pool.select_at(&query, cut).count());
```

## What crosses the boundary

A session and its row numbers survive. So do all earlier bodies, revisions, claims, gaps, dictionary spellings, sample bits, source associations and static address translations through the chosen row. A filter never determines what is saved. A held export excludes words, content and links that arrive after the cut. The image has no executable entry point. Use the supervisor's project document for restoration.

The writer emits each distinct 64 KiB payload block once. A body refers to a list of block offsets. The final block can be short. Two spans can therefore share bytes even when neither body is contiguous. `FrozenBytes::chunks` always borrows. `contiguous` succeeds only for one continuous range. A whole-image SHA-256 detects accidental damage. The checksum cannot identify an author or make an untrusted file safe to execute.

A reader verifies the checksum, variable-length directories, runs and column bounds. Row lookup checks tags and references. Do not infer that an image is authentic or that every claim in it is true. The portable reader retains one immutable input slice and requires no per-column allocation. Encoding writes a new representation and uses temporary metadata and up to one column of scratch space. The terminal may allocate text and collect an instruction crossing two separate blocks into a 15-byte local array.

## Layout

All numbers are little-endian. File offsets are absolute unsigned 64-bit byte positions. Directories contain one offset per item and the offset of the directory itself as a final sentinel. Word IDs start at zero. Row and body IDs start at one. The v1 kind, relation and evidence tags follow the declaration order in [lib.rs](../lib.rs). Preserve those assignments.

| Region in file order | Contents |
| --- | --- |
| 28-byte header | ASCII `HALOCOL`, version byte 1, 64-bit epoch, then three 32-bit counts for rows, words and bodies |
| Payloads and body table | Distinct raw blocks, then one 32-bit length and an offset per block for each body, then the body directory |
| Strings | UTF-8 bytes, word directory, then one 32-bit word ID per key in lexicographic order |
| Address runs | First instruction ID and address space ID as 32-bit words, then the 64-bit first address |
| Source witnesses | Sorted triples of 32-bit line name, origin row and first matching claim |
| Pages | Up to 1,024 records per page, then the page directory |
| 48-byte footer | Starts of body directory, word directory, address runs, source witnesses, pages and page directory |
| 32-byte digest | SHA-256 of everything through the footer |

A page stores kind, evidence, relation, name, type, X, Y, Z, nanoseconds and the next version, in that order. Relation zero means absent. Present relations use tag plus one. Payload words use [the live layout](../columns.rs). For a path, the last visible version carries 1 and an earlier version carries its successor's row ID. Other records carry 0. A path is current at a cut when its marker is 1 or greater than the cut.

Each column starts with a 64-bit base and a descriptor byte. Zero repeats the base. 255 adds the zero-based lane number. 254 stores a 16-bit split point and a second 64-bit value. A zero split alternates the two values starting with the base. A positive split switches to the second value at that lane. Use this form only if smaller than the general encoding. Other descriptors give the number of bits per unsigned difference from the minimum, chosen from 1, 2, 4, 8, 16, 32 or 64. Sub-byte values fill low bits first. Every lane has a direct offset. No scan of previous values is needed.

For a compatible change, run the [codec and query tests](tests.rs), save a real compiler fixture and open it on the other host. Introduce a different version for incompatible bytes and preserve a reader for the prior version.
