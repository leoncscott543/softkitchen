# Keep the previous program running

## Sub-features

Reject a broken draft, resolve an ambiguous entry point, replace a live run and stop its descendants.

## How to get to it (user POV)

Open a disposable folder containing a long-running `main.py` with `halo path-to-folder`. Wait for the watching message. Break the syntax, save and observe the output. Fix the source so the new program prints a different message. Press Enter to stop.

## Driving it with the terminal harness

Run `python -B .agents/skills/verify-halo/scripts/prove.py watch`. A failed check must leave the same process token printing. The repaired save must print the replacement message. A second entry point must leave the running program's build directory intact. Enter must stop the supervised child as well as its parent.

## Gotchas

A process ID can be reused. The test compares a random token too. A watch owns standard input. Run each example in its own directory and session.
