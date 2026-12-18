---
name: kitchen-delivery
description: Ship authorized Softkitchen features from an issue through isolated Git work, a checked pull request, the main build and any Halo release. Use for new features, coordinated handoffs, failed CI or release checks.
---

Read [the Kitchen instructions](../../../AGENTS.md), the latest [journal entry](../../../JOURNAL.md) and the relevant [feature](../../../FEATURES.md). Keep the chef's scope. Review-only and local requests stay local. For authorized delivery, follow [the contributor guide](../../../CONTRIBUTING.md).

1. Run `python -B scripts/kitchen.py status` for open issues, reservations and PRs. Check `git status --short` and `git worktree list` for local work. Agree on files with the current owner. Reserve an unclaimed issue with `python -B scripts/kitchen.py start 42` using its real number. For new work, use `start --title "..." --goal "..."` with one observable result. Change to the printed worktree. If a claim exists, coordinate the handoff and preserve its history.
2. Try the feature and the failure case before editing. Review each diff and new file for private data. Commit and push each useful unit with `python -B scripts/kitchen.py save -m "..." -- file1 file2`. Leave unrelated paths alone. Check the branch run.
3. Use [verify-halo](../verify-halo/SKILL.md) for product work. Update the feature guide and record the effect a user can see. Check `git status --short` and `git diff origin/main...HEAD`.
4. Run `python -B scripts/kitchen.py ship --proof "..."` with the steps, result and honest limitations. Use `--draft` to leave a decision open. The default path tests and pushes, asks GitHub to merge under the branch rules and follows delivery. A detached run resumes with `python -B scripts/kitchen.py follow 123` using the PR number.
5. Leave `ship` running to absorb clean changes to main while auto-merge stays enabled. A detached `follow` never pushes. If someone paused a merge or changed the branch, check with them before resuming. Repair a red PR on its own branch. If the change already merged, use the same run's failed-job retry for a transient upload or a new issue and PR for a source fix. Leave published tags and assets intact.

Report the issue, PR, specific build and any verified release URL. Distinguish tests on a host, emulation, linking and device runs. A green branch checkpoint alone proves none of the later steps.
