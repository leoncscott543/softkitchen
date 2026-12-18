# Can I look without running anything?

Run `python -B .agents/skills/verify-halo/scripts/prove.py core` from the repository root. Add `--binary ./Halo.exe` for a trusted download matching the checkout.

The [terminal test](../../../../halo/test_cli.py) gives Core a Python program that would leave a marker if it ran. A file query should list the source and a similarly named guide while excluding the synthetic `.env.local` and `.codex-attachments` folder. An explicit attempt to run the program in Core mode must fail. Check that there is no marker or project document.

The second case opens `--mcp` on another disposable folder. Check discovery and tool listing first. Both must return `ttlMs` and `cacheScope` for clients that check the response types. Hold a page, change `1+1` to `9+1`, then read the first bytes again. Both directions should identify the same revision link. An earlier view must reject the new ID. The tools must distinguish an empty body, binary data and an absent body.

The third case opens one saved image with `--mcp --open` in two processes. After an edit on disk, the earlier ID and bookmark should still return identical bytes. Truncating the disposable image must stop the server before it emits a reply.

This checks one small directory. For the compiler and a live project, use [Halo Core](../../halo-core/SKILL.md) and [the one-bit example](../../../../halo/CORE.md#follow-one-bit).

Use [Save one moment](../../../../halo/CORE.md#save-one-moment) on a trusted fixture. Compare the matching output, including IDs and bits. Reuse the destination and verify that the old file survives. On Windows or Linux, `cargo test --locked --test core_cli peer_sees_an_immutable_prefix` holds one view while a second process queries it. The filter applies only to the display. Keep the whole export private.
