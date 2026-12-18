# Software universality in the age of the Great Software Revolution

[Softkitchen](../README.md) · [The Software Singularity](../SINGULARITY.md) · [Try Halo](../halo/RELEASE.md)

I think one of the most interesting things we're going to do with AI is go back and finish a lot of software.

Think about how often a perfectly good idea ends with “I'd love to use that, but I have a Mac.” Or “My laptop's too old.” Or “We'd have to get the whole shop to switch over.”

Somewhere there's a person with the right problem, a computer perfectly capable of doing the work, and a piece of software written for precisely that purpose. And somehow we've arranged things so the three of them can't get together.

I'd like us to spend some of our newfound engineering capacity on that.

## Who gets the next copy?

I can build Halo on my Windows workstation, put it in a public repository and tell everybody in the world they're free to use it. Now try handing that executable to somebody writing C on a little Arm board over SSH.

They have a terminal, an editor, a compiler and the source code. They can already build and run their project. Which part of watching a file change requires them to buy my computer?

**I think software built with agents should be universally portable for its intended use.** When someone has everything the work requires, the hardware and environment they chose should be their business.

## The expensive part is doing it again

It's easy to say, “Just port it.” A port is a promise to keep coming back. Six months from now a change to the way we launch a process on Windows might break the way we stop one on Linux. Who's going to find that out? Who's going to get hold of the other machine, reproduce the problem, fix it and make sure the next release gets there?

For a small team, every new environment used to compete pretty directly with the next thing they wanted to build. I think agentic engineering gives us a chance to renegotiate that trade.

An agent can learn how another system creates a process, write a small implementation, try to break it, and leave a test behind. We can give another agent the job of finding out where the two implementations disagree. Every time we change Halo, that test can ask again on behalf of somebody working on a machine none of us owns.

What excites me most about the Great Software Revolution is who we can finally afford to include.

## Be precise about what travels

Suppose you start Halo, save a dozen edits, then press Enter to stop watching. Tomorrow you come back and find twelve copies of the old program still running.

That's a portability bug even if the code compiled on every machine we tried.

On Windows we use job objects. On Unix we use process groups. The thing we owe the person at the terminal is a way to stop the work they started. Our [terminal test](../halo/test_cli.py) starts a program that starts another program. When we ask Halo to stop, we check that both have let go of the terminal's output pipe.

I'd like every project in this kitchen to answer four questions.

1. **What does someone need to be able to do?** Write down one whole experience, including what they need to save and carry away.
2. **What does the experience actually require?** Name the memory, timing, devices, permissions and connectivity it depends on. Try it with less.
3. **What can change from machine to machine?** Give each system room to do the work its own way. Keep the meaning of the result and a way to move the person's work between them.
4. **Who will notice when we break it?** Give each supported environment a continuing place in the release process. Tell people which parts we ran, which we simulated and which we only managed to compile.

## Our first obligation is to try it ourselves

For [Halo](../halo/README.md), the experience I want to travel is small enough to say in one breath. Open a terminal, point at a project, press Enter, and see what you're making come to life as you work.

On a laptop, Halo and the product can run side by side. On a small Linux machine, I might do the whole thing over a serial terminal. If I'm writing firmware for a chip with a few kilobytes of RAM, the computer on my bench can do the watching and compiling. The chip gets to spend its memory on the job I bought it for.

Our [release workflow](../.github/workflows/halo.yml) is a first pass at carrying that responsibility forward. Getting a program to print its version under emulation buys us a little confidence. Sitting down at that terminal, breaking a build and getting back to work buys us considerably more.

The [Software Singularity](../SINGULARITY.md) asks how much of the distance between a human idea and a running machine we can close. Universality asks a question I care about just as much.

**Whose machine?**
