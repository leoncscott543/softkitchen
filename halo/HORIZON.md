# Read a project at a moment

[Core](CORE.md) · [Rust API](core/horizon.rs) · [Tool signatures](inspect/mcp/tools.rs) · [Tests](../tests/horizon.rs)

An `Id` names one record. A `Moment` sets the last visible row. Keep it across edits.

```rust
use halo_core::{Pool, Select};

let mut project = Pool::new()?;
let first = project.put("main.c", "c", b"1+1")?;
let then = project.moment();
project.put("main.c", "c", b"9+1")?;

let past = project.at(then)?;
assert_eq!(past.head("main.c").unwrap().id, first);
assert_eq!(past.bytes(first)?.unwrap().to_vec(), b"1+1");
assert_eq!(past.query(Select::To(first))?.count(), 0);
assert_eq!(project.view().query(Select::To(first))?.count(), 1);
```

The edit adds a revision link. Both directions return the same claim ID, role, scope and evidence. Use `past.read(id)?` for a row, `past.location(id)?` for a static instruction address and `Moment::through(id)` to stop at that row.

## Share a bookmark

With a [built Halo](CORE.md), save a moment outside the folder. Choose a new destination.

```sh
halo --core --once --save dinner.core.halo halo/fixtures/dinner
halo --core --open dinner.core.halo --query "kind=file head"
```

```rust
let data = std::fs::read("dinner.core.halo")?;
let project = halo_core::Frozen::open(&data)?;
let file = project.view().head("main.c");
```

The image and a live `reader.pool()` support the same calls. A [saved image](CORE.md#save-one-moment) keeps its session and bookmarks. Watching the folder afresh starts a new session.

## Hand off one moment

Keep the `at` from a query. With the same recording open, give that string to a new reader. Use `{"select":{"since":"<bookmark>"}}` to see what arrived next. For an earlier file, pass the bookmark as `at` to `halo_read`. A revision link points from the new file ID to its predecessor. Read those two IDs when the contents matter.

The bookmark sets a position. The recording determines what a reader can access. To withhold later changes, [save the held prefix](CORE.md#save-one-moment) and open only that image. A reader given the full image can look past the bookmark.

## Give an agent two tools

In a trusted MCP client, launch `halo` over stdio. Use absolute paths if the client starts elsewhere.

| Arguments | What the client can read |
| --- | --- |
| `--mcp DIR` | A new live session watching this folder |
| `--mcp --open dinner.core.halo` | Only the saved history, with the same IDs |
| `--mcp --build DIR` | A live session with [compiler evidence](CORE.md#follow-one-bit) for trusted inputs |

`halo_query` returns `at`, `records` and `next`, newest first. `halo_read` takes one `id` or `path`.

| Question | Tool | Arguments |
| --- | --- | --- |
| What was last seen at each path? | `halo_query` | `{"select":"state"}` |
| What happened most recently? | `halo_query` | `{"select":"timeline","limit":5}` |
| How did one file change? | `halo_query` | `{"select":{"history":"main.c"}}` |
| What did we capture? | `halo_read` | `{"path":"main.c"}` |

Pass `at` to either tool to hold the view. A row's `through` gives its arrival moment. Copy the whole ID (`#`) or moment (`@`), including the session. Later IDs and foreign bookmarks fail.

- Pick one selector. `since` takes an exclusive moment. `from`, `to` and `scope` take a record ID. `kind` and `relation` take a [Core name](core/lib.rs), such as `instruction` or `input`.
- A query returns up to 32 records by default, at most 64. Continue with the same selector and `at`, passing `next` as `before`. A null `next` ends the result.
- A read returns up to 4,096 bytes. Continue with the same record ID and `next` as `offset`. A valid UTF-8 window gives `text`, any other window gives `hex`. Null data means no body was captured. An empty file gives empty text.

**Treat captures as private.** Clients can see historical content and may send it onward. Only the launcher chooses a project or enables builds. Compilers run with your permissions. Core never launches the resulting product.

The timeline follows publication order. It includes observed gaps and removals. It cannot reconstruct missed saves or prove which instructions ran. See [capture limits](CORE.md#memory-and-limits).

Run `cargo test --locked --test horizon` for the reader and `python -B .agents/skills/verify-halo/scripts/prove.py core` for the [executable checks](../.agents/skills/verify-halo/features/core.md).
