# Can I look without running anything?

Run `python -B .agents/skills/verify-halo/scripts/prove.py core` from the repository root. Add `--binary ./Halo.exe` for a trusted download matching the checkout.

The [terminal test](../../../../halo/test_cli.py) gives Core a Python program that would leave a marker if it ran. A file query should list the source and a similarly named guide while excluding the synthetic `.env.local` and `.codex-attachments` folder. An explicit attempt to run the program in Core mode must fail. Check that there is no marker or project document.

This checks one small directory. For the compiler and a live project, use [Halo Core](../../halo-core/SKILL.md) and [the one-bit example](../../../../halo/CORE.md#follow-one-bit).

Use [Save one moment](../../../../halo/CORE.md#save-one-moment) on a trusted fixture. Compare the matching output, including IDs and bits. Reuse the destination and verify that the old file survives. On Windows or Linux, `cargo test --locked --test core_cli peer_sees_an_immutable_prefix` holds one view while a second process queries it. The filter applies only to the display. Keep the whole export private.

Try [the explorer](../../../../halo/CORE.md#explore-a-project) in a terminal. Unfold with `*`, maximize with `z`, change a directory and look for the new path. Jump to a line with Ctrl+P, press Space and change the file. The held bytes should stay put while the header advances. Test the same route with a mouse, in 80 columns and with `NO_COLOR`. Try an absent path and cancel the prompt.

With a release build and CPython 3.11 or newer, `python -B scripts/trace_python.py --demo` executes the bundled counter. [Follow the last store](../../../../halo/CORE.md#watch-a-line-execute) to the integer 3, its two set bits and the original source. Step with `.` from a store to the next load on a different line. Play and pause with `r`. Check that one Esc takes you back. Check `cargo test --locked --test core_cli navigate_an_appending_trace` for the equivalent pipe and saved-session queries.
