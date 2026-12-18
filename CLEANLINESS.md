# Project cleanliness

**When things explode, encapsulate, objectify, componentize, and concatenate.**

One of the first signs of a mess is the sentence “Oh, and remember to…”

“Put the new executable in a temporary directory. Oh, and remember to keep that directory around while the program runs. And if the next build fails, remember which directory to clean up.”

I’d like to remember one thing. **The running program gets to keep its build directory.** Can we arrange the code so that’s what happens?

The same question works at every scale. Open a directory and look at its modules. Open a module and look at its types and functions. Open a function and look at the values it carries around. Where are we asking someone to hold the pieces together in their head?

Watch what happens when you make a small change. If adding one language means learning how to shut down a process on Windows, pull those decisions apart. If changing one rule means editing five files in lockstep, bring the rule back together.

## Encapsulate

*What can the caller safely forget?*

The [terminal](halo/cli.rs) asks a project to run once or watch for edits. It can do both without knowing how Windows stops a family of processes. That detail lives inside the [supervisor](halo/supervisor/mod.rs).

Inside the supervisor, a [`Stage`](halo/supervisor/build.rs) creates a directory and cleans it up when its owner lets go. There’s one place to check which paths Halo can remove. Every early return gets the same cleanup.

## Objectify

*What thing keeps turning up in pieces?*

Give a directory a name you’d use in conversation. “Where does Halo decide whether to replace the running program?” is a useful test of the name `supervisor/`.

Look for the same clue in a parameter list. A revision number, a temporary path, and the commands that write there used to travel separately. A `Candidate` owns its `Stage` and its `Plan`. When a watched program starts, the `Product` takes ownership of both the stage and the process. The types tell us who’s responsible at each moment.

## Componentize

*What should we be able to change on its own?*

| If we want to change… | Start here | A question we can test |
| --- | --- | --- |
| How a save settles | [`watch.rs`](halo/supervisor/watch.rs) | If a scan fails between two matches, do we wait for two fresh ones? |
| How Halo picks a tool | [`adapters.rs`](halo/supervisor/adapters.rs) | When `Cargo.toml` and `main.rs` coexist, who builds the program? |
| When a build can replace the product | [`build.rs`](halo/supervisor/build.rs) | If I save again during compilation, does the stale result get discarded? |
| How a task stops | [`process.rs`](halo/supervisor/process.rs) | When I press Enter, does the child process let go of the terminal too? |

The rule applies inside a file too. The watcher can *check* whether a build is current without *accepting* a new snapshot. If checking consumed the edit, the next build could disappear. Those operations deserve distinct names even though they read the same files.

## Concatenate

*Can we put the pieces back together and read the whole thing in order?*

Follow [one run](halo/supervisor/mod.rs) from the terminal.

```rust
Stage::new(1)?.plan(self)?.run_once()
```

Each step hands the next one what it needs. A failed step stops the sequence. The caller can read the whole operation in one line and open any part to see how it works.

Try that with the directory tree too. If three tiny files always open together, share private details, and change for the same reason, put them back together. If a directory only adds another click on the way to its only file, try taking it away. Our [first Rust host](halo/main.rs) still fits in one file.

## Leave a way to tell

Pick one real edit. Find where it belongs, make it, break it, and recover. A useful cleanup makes the next edit easier to locate and the consequences easier to check.

Try the [terminal test](halo/test_cli.py) that adds a second entry point to a running Python project. Halo can’t choose a program. The old process keeps answering, its build directory stays put, and the rejected attempt leaves no directory behind. Remove the extra file and the next run gets a fresh directory.

Run the checks from the repository root. The terminal suite exercises that handoff in a temporary project.

```sh
cargo test --locked
cargo build --locked --release
python -B halo/test_cli.py
```

That’s how far this example goes. A successful build can still fail to launch after Halo stops the old process. The [law of continuity](halo/ARCHITECTURE.md#the-law-of-continuity) asks us to go further.

[Back to Softkitchen](README.md) · [Design manifesto](AGENTS.md)
