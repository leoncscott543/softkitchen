# Softkitchen

*What if the place where you use a piece of software could also be the place where you make it?*

[Why Kitchen](KITCHEN.md) · [Journal](JOURNAL.md) · [The Software Singularity](SINGULARITY.md) · [Halo](halo/README.md) · [Software universality](universality/README.md) · [License](#license)

I keep hearing about software factories. I want a kitchen.

A factory can get extraordinarily good at turning out as much stuff as possible, as cheaply as possible. It can get just as good at turning out crap.

A kitchen starts with different questions. Who's coming over? What do they love? What did we get at the market this morning? What do we know how to do with it? What would be fun to try?

A taco truck, a Michelin-starred restaurant, and your grandmother's kitchen can all make the best meal of your life. The ingredients, the budget, the neighborhood, the culture, the cook's taste, and the people at the table all have something to do with what *best* means.

I want to build a software kitchen for humanity. I'm calling it **Softkitchen**. It's an open-source project to rethink what coding, architecture, and engineering mean when people and their agents can shape a product together as it runs.

## The chef can still cook

You're the owner and head chef. Agents can research an ingredient, prep a station, write an implementation, test it, and clean up afterward. They might do all the cooking. You might never need to pick up a knife.

But there's a kind of understanding you get from doing the work. You know which part almost broke, which shortcut surprised you, and what you tried three times before it felt right. When a hundred agents are moving faster than you can read, you can lose that understanding while remaining nominally in charge.

**How much labor you delegate and how closely you know your product should be independent choices.**

Often you discover what you want to make while you're making it. Often the person using it gives you a better idea. [Kitchen](KITCHEN.md) starts with the freedom to be there for both discoveries, however much work you hand off.

## One real-time runtime

I want to bring the whole software stack into reach from inside the running product. You and your agents should be able to start with something a person experiences, follow it through the source, compiler, binary, and ABI down to the machine instructions, change a decision together, and feel the difference back where you started.

That's the ambition behind [the Software Singularity](SINGULARITY.md). [Halo](halo/README.md) is the kernel we're building toward it. Today's [terminal](#try-halo) handles one small part of that work.

## Try Halo

**[Download Halo.exe](https://github.com/leoncscott543/softkitchen/releases/latest/download/Halo.exe)** · [Release notes and checksum](https://github.com/leoncscott543/softkitchen/releases/latest) · [Builds and tests](https://github.com/leoncscott543/softkitchen/actions/workflows/halo.yml)

One app, `Halo.exe`. One file for each project, like `hello-world.halo`.

Open `Halo.exe` on Windows. On Linux or macOS, run `chmod u+x ./Halo.exe && sh ./Halo.exe` in a terminal. The download can lose its execute permission. Paste the path to a trusted project and press Enter. A blank line selects the current directory. Halo uses the project's installed tools to build and run it, then watches for edits.

When the first detected program starts, its `.halo` file appears beside the source. Save an edit in your editor and watch what happens. Press Enter to stop. Next time, give Halo the folder or the document. On Windows you can drag the document onto the app.

To move a project, close Halo and take just the document to an empty folder. Opening it there recreates the saved files and resumes work. **The document contains local, unencrypted source history.** Only open projects you trust. Read the [built-in guide](halo/RELEASE.md) with `--readme` or export a copy with `--readme README.md`.

From a source checkout, open Bash with Rust 1.85+ and a C compiler installed. The first launch builds Halo if a matching binary is missing. Try our [first program](hello-world/main.c).

```sh
./halo.sh hello-world
```

The program prints one line.

```text
Hello World ! 1+ 1 = 2
```

Change the first `1` inside the quotes to `9` and save. You'll see `9+ 1 = 2`. Undo that edit and change the calculation outside the quotes to `9 + 1`. You'll see `1+ 1 = 10`. Restore the file and press Enter to stop. For a single run, use `./halo.sh --once hello-world`.

Where did the addition happen? In a separate inspection build, Clang had already worked out the answer by the time it emitted LLVM IR. The [walkthrough](halo/KERNEL.md#where-did-the-addition-go) shows how to see that for yourself. Even here, looking only at the running program would miss part of the story.

## What we're building toward

- [The design manifesto](AGENTS.md) gives the people and agents working here six questions to bring to a design decision.
- [The law of continuity](halo/ARCHITECTURE.md#the-law-of-continuity) starts with a promise. Once the product works, you should be able to break the next build and still use the last one.
- [The five layers of Halo](halo/ARCHITECTURE.md#five-layers) explain how Core, Engine, Memory, and View surround the fifth layer, the working product itself.
- [Hot Skillet](hotskillet/README.md) is our design for an agent context runtime. How much better could our agents get at making software if they could query everything we've learned about it in the time it takes to ask?

The [terminal supervisor](halo/cli.rs) can keep a live process through a failed compile or syntax check. Recovery across bad launches, instruction-level observation and a shared history for humans and agents are still research goals.

## Portability and releases

[Software universality in the age of the Great Software Revolution](universality/README.md) explains why we want Halo to work wherever people write software. The [workflow](.github/workflows/halo.yml) reads the [release targets](scripts/targets.json) on pull requests, merges to main and manual runs.

| What CI checks | Platforms |
| --- | --- |
| Builds and runs the terminal integration suite | Windows x86, x64 and Arm64, macOS Intel and Apple silicon, Linux GNU x64 and Arm64 |
| Checks static linking and runs Halo under QEMU to build and run C on the host | Linux musl x86, x64, Arm hard-float, Armv7 hard-float, Arm64 and RISC-V 64 |
| Links with the NDK and inspects the ELF header | Android API 24, Armv7, Arm64, x86 and x64 |
| Runs the extracted Android executable, launches a C program and restores three edits | Android API 34 x86-64 emulator, through `adb shell` |
| Checks Rust compilation only, without packaging | FreeBSD x86, x64 and Arm64, NetBSD x64, illumos x64, Linux GNU PowerPC64LE, s390x and LoongArch64. Solaris x64 checks just the first C host written in Rust. |
| Uses Halo on a host to compile bare-metal object files | Thumbv6-M, Thumbv7E-M hard-float and RV32IMAC |

The Linux x64 integration job requires all language tests. The [host checks](halo/test_cli.py) cover project detection, explicit commands, failed builds, recovery and shutdown. The [original Rust host](halo/KERNEL.md), CMake and [bare-metal fixture](halo/fixtures/embedded.rs) have separate checks. Board flashing, physical device tests and package signing are outside this workflow.

The [emulator check](.github/scripts/android.sh) starts with the same package we test on desktop. Linux compiles the C example with the Android NDK and saves a working edit, a broken one and a repair. Inside Android, Halo inspects the C source, launches the compiled example, restores all three revisions and refuses a truncated copy. Running the launcher in a phone terminal and compiling on the device remain [open questions](https://github.com/leoncscott543/softkitchen/issues/7).

The [portable launcher](scripts/portable.c) uses [Cosmopolitan](https://github.com/jart/cosmopolitan) to carry the native builds in one executable. It unpacks the matching program into a private temporary folder, starts it and cleans up on normal exit. The Unix loader can cache a small helper in your home directory. Startup needs a location that allows execution. Windows Arm64 needs x64 compatibility to start the launcher. Apple silicon may need the command line developer tools for its first launch. The [shell fallback](scripts/portable.sh) for 32-bit Linux and RISC-V needs `unzip` or Python 3.

If the host cannot start the launcher, including 32-bit Windows, open the same file as a ZIP archive. The native programs are under `halo-universal/bin`. The extracted folder also has `halo.cmd` for Windows and `halo` for Bash. Android builds target terminal environments. The embedded fixture runs through the host toolchain.

The [packager](scripts/package.py) verifies the target set, binary contents, permissions and guide. CI tests the assembled file on Windows, Linux and macOS. Each [release](https://github.com/leoncscott543/softkitchen/releases) links the download to its checks, checksum and source. Compare `Get-FileHash .\Halo.exe` in PowerShell or `shasum -a 256 Halo.exe` on Unix with the published SHA-256. With GitHub CLI, verify the build provenance using `gh attestation verify Halo.exe -R leoncscott543/softkitchen`. Individual platform builds remain available as CI artifacts.

I want our shared experience of making and using software to be more fun, more creative, and more human. There's a lot more to being alive than being productive.

## How to get involved

[Try a feature](FEATURES.md) · [Pick an issue](https://github.com/leoncscott543/softkitchen/issues) · [Ship a change](CONTRIBUTING.md) · [Agent skills](third_party/README.md)

Read [Project cleanliness](CLEANLINESS.md) for how we organize directories, modules, types, and functions as the kitchen grows.

Try the [kernel smoke test](halo/KERNEL.md#check-the-boundary), or bring a small example from a toolchain you know well. Where did you lose the connection between what you wrote and what you experienced? A reproducible case where the proposed model gives the wrong answer is especially useful.

## License

Softkitchen, including Halo, the documentation, and the examples, is available under either the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT License](LICENSE-MIT), at your option.

SPDX license expression `Apache-2.0 OR MIT`

The optional [Open Factory submodule](third_party/README.md#source-and-updates) retains its upstream license and notices.
