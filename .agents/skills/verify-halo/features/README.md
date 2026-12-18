# Halo terminal checks

[Run the verification skill](../SKILL.md) · [Public features](../../../../FEATURES.md)

| What a person wants to do | Argument to `prove.py` | Evidence |
| --- | --- | --- |
| [Run once or supply a command](launch.md) | `launch` | Output, arguments, input, exit code and absence of a new document |
| [Keep working through a bad edit](watch.md) | `watch` | The previous process survives a failed check and a valid edit replaces it |
| [Move or recover source](history.md) | `history` | A usable copy, an untouched original and refusal to launch a corrupt record |

Use `all` for all three.

[Halo Core](../../halo-core/SKILL.md) has a separate [Rust terminal harness](../../../../tests/core_cli.rs). Run `cargo test --locked --test core_cli` to open an empty directory, hold a view through an edit, inspect the earlier bytes and recover an unreadable file. The [compiler and burst checks](../../../../halo/MEASUREMENTS.md#repeat-the-checks) are opt-in. The `prove.py` receipt covers only the three groups above.
