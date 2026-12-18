# Deliver a change to Softkitchen

Pick a [feature](FEATURES.md). Describe one thing a person will be able to do and how you'll know it works. For example, give Halo a broken edit while the previous program is still running. Which program can you use afterward?

## One issue, one owner, one worktree

Agents can use [Kitchen delivery](.agents/skills/kitchen-delivery/SKILL.md) and [Verify Halo](.agents/skills/verify-halo/SKILL.md) directly. [Poteto mode](.agents/skills/poteto-mode/SKILL.md) connects those steps to the optional [Open Factory skills](third_party/README.md). All three guides live in this repository. The commands below work independently of your choice of editor or agent.

Use Python 3.11+, Git 2.38+, stable Rust with Clippy and rustfmt, and a [C compiler](README.md#try-halo). A contributor can use a fork and a normal pull request. The commands that publish work require write access to `leoncscott543/softkitchen` and an existing GitHub sign-in through Git or `gh`. Keep credentials in your credential manager.

From an upstream checkout, see who's working on each issue.

```sh
python -B scripts/kitchen.py status
```

The report reads open issues, assignees, GitHub branches, worktrees in this clone and open pull requests. A branch can be reserved before the label appears. A local worktree can outlive a network interruption. Check either signal with the owner. A fork with the same branch name appears separately. The report leaves local paths out and never claims work. “No claim seen” describes that moment. Only `start` reserves a branch.

Use **one** of the following ways to start.

```sh
python -B scripts/kitchen.py start 42
python -B scripts/kitchen.py start --title "Preserve the last working run" --goal "The first program keeps running after a syntax error."
```

The number is an example. `start` reserves `feature/42` on GitHub, marks the issue in progress and prints the path to a sibling worktree based on `origin/main`. Change to that directory. A simultaneous claim loses at branch creation. An interrupted reservation stays visible. Check the issue, GitHub branch and `git worktree list` before resuming with its owner.

Agree on the files each agent owns. If you need a shared file, compare changes and coordinate the edit first. The original checkout can keep its open files and uncommitted work.

## Save a useful step

Inspect new files and the diff. Everything committed to a pushed branch, including earlier revisions and PR text, is public. Use disposable examples. Check for secrets, personal paths, recorded projects and generated output. The helper catches some private filenames. Only the author can judge the contents.

```sh
git status --short
git diff
python -B scripts/kitchen.py save -m "Keep the prior program alive after a failed check" -- halo/supervisor/process.rs halo/test_cli.py
```

Name individual files. `save` refuses pre-staged changes, checks whitespace, commits and pushes the checkpoint. It checks every path component for local attachments and credential files. Removing a private file in a later commit leaves its bytes in Git history, so the helper also checks every outgoing commit. If it stops, move the intended changes to a clean branch before sharing them. Leave private material local.

Each feature push gets quick checks. In a single-branch clone, Git may track only main. The helper pushes the feature by commit ID and preserves that fetch setting. In a shallow clone, verification reads the merge and its parents in a temporary repository.

For a local run without publishing, use `python -B scripts/kitchen.py check`. Exercise the changed behavior yourself and record the recovery path. See the [feature list](FEATURES.md) for examples.

## Ship and stay with the result

```sh
python -B scripts/kitchen.py ship --proof "Started the sample, saved invalid C and observed the previous process still running. Fixed the source and saw the replacement start."
```

Supply your own observations. `ship` brings in a clean merge of current main, prepares the version if needed, runs local checks, pushes and opens or reuses the issue's pull request. It requests GitHub auto-merge and follows the exact revision through the resulting main build. An external contributor can do the same checks locally and open a PR from a fork. A maintainer handles the merge.

The PR inherits the open issue's labels and milestone. Labels already on the PR and a reviewer's choice of milestone stay in place. The **in progress** label belongs to the issue alone. Merging a PR with `Closes #42` into main closes that issue. A [separate job](.github/workflows/issue.yml) removes the work label after checking that the issue is still closed. That job can edit issues and never checks out PR code.

* Use `--draft` with `ship` to leave the PR open for a decision. Mark it ready on GitHub before shipping again. Disable auto-merge on the PR to pause an active delivery.
* Use `--detach` to leave GitHub working. Resume with `python -B scripts/kitchen.py follow 123` using the **PR number**. Check the links it prints. A changed head, a conflict or a failed job needs attention.
* If another feature lands first, a running `ship` updates its own PR while auto-merge is enabled. It checks for conflicts before merging main, recalculates the release number and tests the combined work before pushing. A changed head, paused merge or conflict stops the update. Detached PRs need another `ship` if they fall behind. `follow` only observes.
* On failure, read the first failing job and reproduce it. Save a fix on the same feature branch. Resolve conflicts with the other owner. Preserve their commits and avoid force pushes.

`main` is the default branch. For changes that need to be exercised together, open PRs against `develop` and then a PR from `develop` to `main`. Both branches require a current **Kitchen CI** result from GitHub Actions and resolved review conversations. Maintainers can request review. The rules allow one authorized person or agent to ship without a second account. Neither branch accepts direct updates, force pushes or deletion.

## What reaches a release

The [workflow](.github/workflows/halo.yml) checks the diff against the base commit. All PRs run source and recovery checks. Product, workflow and integration-test changes run the [platform matrix](README.md#portability-and-releases). A manual run also tests the distribution. Only a protected push to `main` with a new Halo version publishes it. The first delivery of the release workflow uses the existing version.

[Version planning](scripts/version.py) recognizes the app, launcher, packager and files bundled with the app. `ship` advances the Halo patch in the root manifest and lockfile. When the optional lab's lockfile is tracked, the same commit updates its local Halo dependency. The lab keeps its own version. To choose a larger release, commit the matching Halo version in all of those files. To prepare a patch by hand after committing your work, fetch main and run `python -B scripts/version.py prepare`. Ordinary notes, skills and issue forms leave the version alone.

The checks run with read-only access. Separate jobs attest the tested bytes and upload `Halo.exe` and `SHA256SUMS` to a draft. The [publisher](scripts/release.py) downloads and compares both assets before publishing. The final job checks the public tag, download, provenance, version and Hello World output. A build attestation records where the binary came from. Platform code signing and physical Android testing remain open.

Every full build runs the packaged Android executable in an API 34 x86-64 emulator before it can pass **Kitchen CI**. To repeat the test on a public download, open [Android release check](https://github.com/leoncscott543/softkitchen/actions/workflows/android.yml), choose **Run workflow** on `main` and leave the tag blank for the latest release. A tag such as `v0.1.3` selects an earlier build. The job checks the checksum and build attestation first. It applies today's [handoff checks](scripts/handoff.py), so an old release may fail a newer privacy check. The summary shows the tested digest and the limits of the run.

To [test a transfer](scripts/handoff.py) yourself, run `python -B scripts/handoff.py save ./Halo.exe sample-transfer` on Windows with the checked download. It creates its own disposable project and writes a synthetic document and fingerprint into a fresh folder. Take that folder and the same download to Linux, restore execute permission, then run `python3 -B scripts/handoff.py verify ./Halo.exe sample-transfer`. The check compares the history, restores a failed edit, runs the two good revisions and rejects a short copy. CI keeps the synthetic fixture for one day. Use the same Halo release on both hosts.

On a failed upload, rerun the **failed jobs** of the same run to reuse its exact artifact. Matching uploads survive a retry. Unexpected files, different bytes and conflicting tags stop publication. If verification fails after publication, inspect the linked checks, use an earlier [release](https://github.com/leoncscott543/softkitchen/releases) and ship a corrected version through a new PR. Preserve existing downloads and the protected `v*` tags. Back up the project document before trying an older version with it.
