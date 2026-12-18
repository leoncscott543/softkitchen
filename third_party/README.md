# A skills library for Kitchen

Kitchen can borrow [Lauren Tan's pstack](https://github.com/cursor/plugins/tree/46125561306434d8a1d7745d540d8932ab0cd2a2/pstack) while we learn which tools people want here. The [Open Factory port](https://github.com/itsmekeyan/open-factory/tree/0b44aaf311e15a24b6a19bd5449ff7b6579e155e) packages 52 skills for Codex and Claude Code. We pin its source as a Git submodule so an upstream edit cannot silently change a workflow.

## Try it in this checkout

From the root of a worktree, fetch the library once. The usual Halo build and tests work without it.

```sh
git submodule update --init --checkout --depth 1 -- third_party/open-factory
git submodule status -- third_party/open-factory
```

The status should begin with a space and `0b44aaf`. A leading `-` means the checkout is empty. A `+` means the revision differs. Inspect changes before switching a checkout that someone else is using.

Open `third_party/open-factory/plugins/pstack/skills/<name>/SKILL.md`. Try `principle-prove-it-works` on the release download, `principle-separate-before-serializing-shared-state` when two agents want one branch, or `principle-make-operations-idempotent` before retrying an upload. See the [full list at this revision](https://github.com/itsmekeyan/open-factory/tree/0b44aaf311e15a24b6a19bd5449ff7b6579e155e/plugins/pstack/skills).

The [Kitchen instructions](../AGENTS.md) apply to the work. Treat library examples, scripts, provider integrations and hooks as optional. Reading a skill grants no permission to send code elsewhere, spend money, change machine settings or publish work. The submodule stays out of Halo downloads.

## Optional Codex plugin

The [Softkitchen marketplace](../.agents/plugins/marketplace.json) points at the pinned local plugin. To install all 52 skills into a Codex profile, run the following from a checkout you intend to keep. These commands change the selected Codex profile. Use a separate `CODEX_HOME` for an isolated trial.

```sh
codex plugin marketplace add .
codex plugin add pstack@softkitchen
codex plugin list --marketplace softkitchen
```

Start a new session and ask for `pstack:poteto-mode`. A normal checkout never runs these install commands.

## Source and updates

The pinned plugin is version 1.0.2. The [MIT license](https://github.com/itsmekeyan/open-factory/blob/0b44aaf311e15a24b6a19bd5449ff7b6579e155e/LICENSE) and [notices for Lauren Tan, Cursor and Jesse Vincent](https://github.com/itsmekeyan/open-factory/blob/0b44aaf311e15a24b6a19bd5449ff7b6579e155e/NOTICE.md) stay with the upstream files. The port documents its changes in `CHANGES.md` and `UPSTREAM.md`.

Review upstream changes, licensing and any new tools before updating the pin in a dedicated PR. Check the local skills and plugin again, update the source links together, then test the ordinary checkout with the submodule absent.
