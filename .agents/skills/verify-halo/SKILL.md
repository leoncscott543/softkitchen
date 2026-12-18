---
name: verify-halo
description: Drive a trusted Halo terminal build or release on disposable projects. Check Core inspection, startup, watch and recovery, source history and restore. Retain a local record of the executable and cases that passed.
---

Read [the Kitchen instructions](../../../AGENTS.md) and latest [journal entry](../../../JOURNAL.md). Use a clean worktree for the version you are checking. Try only trusted projects and binaries.

## Launch and identify the binary

From the repository root, build once with `cargo build --locked --release --bin halo`. Python 3.11+ and a working C toolchain are needed for the following checks. Start with the read-only doctor.

```sh
python -B .agents/skills/verify-halo/scripts/prove.py doctor
```

For a release, first match the [published checksum and attestation](../../../README.md#portability-and-releases). Restore execute permission on Unix. Add `--binary ./Halo.exe` to each command to drive the download directly. Doctor prints the version and SHA-256 and rejects a version that differs from this checkout.

## Drive a feature

```sh
python -B .agents/skills/verify-halo/scripts/prove.py watch
python -B .agents/skills/verify-halo/scripts/prove.py all
```

The [feature map](features/README.md) covers Core, launch, watch and history. The helper runs the [terminal harness](../../../halo/test_cli.py) against that binary. It rejects failures, skipped cases and a binary that changed during the check. The full language suite, kernel and release checks still run separately. Use `python -B scripts/kitchen.py check` for the local suite.

## Evidence and cleanup

Each case owns a temporary project and its child processes. The harness stops its sessions and removes its folders. End a manual watch with Enter. Leave other sessions alone. Keep only the generated JSON under `target/evidence/` for your local record. Confirm it still exists after the run. It records the host, time, version, digest and named passing cases. It cannot prove which source produced an unverified local build.

Report the action, result and failure path with the matching digest and any limits. Keep personal paths, raw output and project files local. Update the feature map and test names together when behavior changes.
