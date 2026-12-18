# What can I try?

Choose a small project you trust. Use a throwaway copy for edits and recovery. The [open issues](https://github.com/leoncscott543/softkitchen/issues?q=is%3Aissue%20state%3Aopen) show current work. An **in progress** label and a feature branch mean someone has picked it up.

| Try this | What you should see | Where to check |
| --- | --- | --- |
| Run `cargo run --locked -- --once hello-world` | `Hello World ! 1+ 1 = 2` with no project capture | [Hello World](hello-world/main.c) and [terminal checks](halo/test_cli.py) |
| Save an invalid edit while a program is running | The previous process survives. A valid save starts its replacement. | [Kernel recovery](halo/test_kernel.py) and [watch tests](halo/test_cli.py) |
| [Carry a project to another folder](halo/RELEASE.md#one-project-one-file) | A Windows project opens on Linux. An incomplete copy leaves the destination untouched. A corrupt document cannot launch the adjacent project. | [History and restore](halo/test_cli.py) · [Handoff](scripts/handoff.py) · [#12](https://github.com/leoncscott543/softkitchen/issues/12) |
| Open [the same download](https://github.com/leoncscott543/softkitchen/releases) on another host | The launcher selects the native executable. Each supported build has a separate [kind of evidence](README.md#portability-and-releases). | [Package tests](scripts/test_package.py) · [Android device check](https://github.com/leoncscott543/softkitchen/issues/7) |
| [Run a download on Android](https://github.com/leoncscott543/softkitchen/actions/workflows/android.yml) | An x86-64 emulator runs the C example. The restored source matches Linux for all three revisions, including the broken edit. | [Emulator check](.github/scripts/android.sh) · [#27](https://github.com/leoncscott543/softkitchen/issues/27) |
| [Ship one change](CONTRIBUTING.md) | A feature branch and PR lead to a checked merge. A versioned build also gets a verified download. | [Branch tests](scripts/test_kitchen.py) · [Release tests](scripts/test_release.py) · [#2](https://github.com/leoncscott543/softkitchen/issues/2) |
| [Check one download](.agents/skills/verify-halo/SKILL.md) | The terminal tests drive the selected executable. A successful run leaves a local record of its digest and passing cases. | [Feature checks](.agents/skills/verify-halo/features/README.md) · [Skill tests](scripts/test_skills.py) · [#3](https://github.com/leoncscott543/softkitchen/issues/3) |
| Put a sample note in `.codex-attachments` beside a source file | The note stays out of agent checkpoints, Core and new snapshots. Earlier history stays readable. | [Project history](.agents/skills/verify-halo/features/history.md) · [#25](https://github.com/leoncscott543/softkitchen/issues/25) |
| [Open a folder](halo/CORE.md) with `halo --core .` and save a file | The stream shows its new bytes. [Build the C example](halo/CORE.md#follow-one-bit) to follow an instruction to source. | [Core terminal checks](tests/core_cli.rs) · [#4](https://github.com/leoncscott543/softkitchen/issues/4) |
| [Explain a missing header](hotskillet/HALO.md#try-both-answers) with and without a compiler log | Both readers find the absent input. Only one can quote the compiler. Neither knows the original definition. | [Reproduce](scripts/missing_input.py) · [Reader tests](scripts/test_missing_input.py) · [#6](https://github.com/leoncscott543/softkitchen/issues/6) |

When a feature ships, replace its question with a short way to try it and the check that protects it. Keep ownership and progress on the issue.
