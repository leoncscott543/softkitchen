---
name: poteto-mode
description: Use Lauren Tan's pstack and the Open Factory library as references for Softkitchen. Reach for this when asked for Poteto mode, factory skills, coordinated agent work, repeatable operations or proof of a change.
---

Start with [Kitchen](../../../AGENTS.md) and the latest [journal entry](../../../JOURNAL.md). Name the next thing a person wants to do. Reproduce it before designing a change. Keep the work small enough to check independently.

Use the [pinned library](../../../third_party/README.md) as a reference. The Kitchen steps below work offline. For the full library, initialize the pinned checkout once, then read just the relevant `SKILL.md` under `third_party/open-factory/plugins/pstack/skills/`.

| When | Read | Apply it here |
| --- | --- | --- |
| Two agents might edit the same file | `principle-separate-before-serializing-shared-state` | Claim an issue and worktree. Coordinate overlapping edits before changing shared files. |
| A change has several parts | `principle-sequence-verifiable-units` | Choose the smallest step with a result the chef can try. Push that step on the feature branch. |
| A release stopped midway | `principle-make-operations-idempotent` | Compare the tag and existing bytes, then resume only the missing work. |
| The build is green | `principle-prove-it-works` | Run the actual download and one recovery path with [verify-halo](../verify-halo/SKILL.md). |
| A check broke | `principle-fix-root-causes` | Reduce the failing example, fix it and keep a regression test. |
| A feature is ready | `make-pr-easy-to-review` | Use [kitchen-delivery](../kitchen-delivery/SKILL.md) and link the change to its evidence. |

The upstream library supplies techniques. Keep project rules, permissions and the chef's decisions in force. Use the local Git and test tools. A reference to external providers, extra agents, credential setup, hooks or automated publishing does not authorize those actions.
