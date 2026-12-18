# Halo

*A real-time source, data, and runtime singularity of software.*

[Why Kitchen](../KITCHEN.md) · [Use the terminal](RELEASE.md) · [Run the first kernel](KERNEL.md#run-it) · [Read the design](ARCHITECTURE.md) · [Open Halo Core](CORE.md)

It still blows my mind that we figured out how to have a casual conversation with ones and zeroes.

Look at what we stacked up to get here. Materials, electrons, transistors, logic gates. Arithmetic, registers, memory, microarchitectures, instruction sets. Assemblers, linkers, loaders, kernels. Languages, compilers, intermediate representations, virtual machines. Protocols and networks that span the planet. Interfaces that let us draw, write, and talk to each other.

Building extraordinary complexity out of relatively simple pieces is one of our superpowers. Each layer lets us put a whole world of detail out of mind while we work on the next one.

Now we can put an AI in a loop with those tools and let it write, run, observe, and revise the software itself. I keep coming back to a thought experiment. Suppose we get as much computation as we want, and machines get astonishingly good at solving every problem we can state precisely. **What do we want to spend our lives doing?**

For me, a lot of the joy is in dreaming up experiences for each other. Sometimes we even invent a whole new medium to work in. I'd like to take that tower of abstractions and bring it back together into a single human creative experience.

## Software Singularity

**Software Singularity** is the idea that we can fold the abstraction hierarchy back onto itself. A person or an agent should be able to address a single moment in the life of a product and navigate its structure, meaning, measured behavior, history, and causes together.

The picture in my head is a wormhole. Fold the stack until two places that used to be a dozen translations apart are neighbors. Touch a number on the screen and reach the compiler decision that helped put it there. Unfold the connection and you can inspect the journey in between.

Take the [first kernel](KERNEL.md). The C source says `1 + 1`. The console shows `2`. In a separate inspection build, the compiler already hands `printf` the constant `2`. A runtime trace alone could leave us looking for an addition that never needed to execute.

**Try it while you work.** Open any directory with `halo --core .`. Press `*` to unfold the [whole tree](CORE.md#explore-a-project) and Ctrl+P to find a file. [Hold the stream through a 4,096-function build](CORE.md#hold-the-stream) or follow [six lines of C down to a single bit](CORE.md#follow-one-bit) with `halo --core --build --goto main.c:4 halo/fixtures/dinner`. Pin a row, change a value, break the build and fix it. The earlier instruction stays within reach.

![A recorded Halo Core session following a C edit through a compiler error to a one-bit difference in the linked image](media/halo-explorer.gif)

[Watch a Python counter run](CORE.md#watch-a-line-execute) with `python -B scripts/trace_python.py --demo` after building the release binary. Follow one assignment through three different values, down to the low bit of each. The recorder runs the example. The earlier [Linux stream recording](media/halo-core.gif) shows a static compiler inspection.

That gives the metaphor a practical test. Start with a recorded result and reach the exact build input behind it. From that input, find the affected observations again. Both directions must agree on which build and run we mean. Remove the supporting record and the shortcut must expose the gap, even if an agent can guess the answer.

**[Kitchen](../KITCHEN.md)** is the larger project. We want people to work on software with their agents from inside the experience they're creating. **[The Software Singularity](../SINGULARITY.md)** is the idea of bringing the whole stack into one real-time runtime. **Halo** is the kernel we're building toward that goal.

## A project with its whole life in view

We want Halo to work like a small, project-scoped operating system. The [first Rust host](main.rs) supervises one build and one native run. The [terminal supervisor](cli.rs) watches a directory and repeats that cycle as files change. Eventually it should keep track of what the software is made of, how it became executable, and what happens as it evolves.

Think of a moment during development when all of these things are true.

- Your editor contains a half-written change.
- An agent has finished compiling a candidate fix.
- The app under your fingers is still running yesterday's build.
- You are replaying a gesture someone recorded last week.

Which version is *the project*? You need all four. You also need to know exactly which one answered each question.

Halo would keep their relationships available at the same time. You could inspect the running build without losing your place in the draft, then try the candidate with the recorded input. Nothing should silently attribute yesterday's behavior to today's source.

## Why Halo?

I think of the running software as a body. Halo is something like a soul that surrounds it. Part of it can reach inside through a hook in the binary. Much of it lives beyond the reach of any one process.

Before the first binary exists, Halo already has something to work with. It can hold our sketches, our code, and the assumptions we made to fill in the missing parts. When the first build runs, we have something real to protect.

I want to be able to break the next build a hundred times and still use the version that worked.

That's the [law of continuity](ARCHITECTURE.md#the-law-of-continuity). Once the product comes to life, Halo has a responsibility to keep a working version within reach. Even a return to an older version becomes a new moment in the life of the same product.

## The product and its reflection

In the [five-layer design](ARCHITECTURE.md#five-layers), the **Product** is the fifth layer. **Core** gives it identity, the **Engine** builds and runs it, **Memory** keeps its history, and **View** lets us explore it. Those four surround the software we actually use.

How much of a product we need to reconstruct depends on the question we're asking. A function and its inputs may be enough to explain a result. Understanding how the product felt to use might also require timing, scheduling, and device evidence. A reconstructed run has its own identity. We can compare it with the original and see where they diverge.

## Hypervision

I use *hypervision* for the ability to follow an experience across levels of abstraction, understand it, and intervene while the work is still in motion.

I want to be able to stay with one moment in the product while changing the question I'm asking about it.

| Perspective | Question | Evidence we'd look for |
| --- | --- | --- |
| Structural | What parts of the system came together here? | Source, build records, loaded code, data dependencies |
| Semantic | What was someone trying to do? | Their account of the experience, the design intent we recorded |
| Empirical | What actually happened? | Observations tied to that run |
| Temporal | How has this behavior changed? | Comparable moments in the product's history |
| Causal | Which decisions made a difference? | Recorded dependencies and the effects of changing them |

I might follow a decision all the way down to a machine instruction. I might turn to the person sitting beside me and ask what they had in mind. Either answer could change what we decide to build.

## The tools we already have

An editor might show a live value beside the line that produced it. A terminal might open a comparison between two builds. A profiler might let you walk from a costly instruction to the feature it serves. An agent might subscribe to a particular change in behavior and bring you the smallest example it can find.

Each is a **viewport**. What it can see, how current it is, and what it can change are independent. A live production trace can be read-only. An offline branch can be editable. A human and an agent can share the same evidence while holding different permissions.

A good first test of Halo is whether I can point at a moment in the product, hand that moment to an agent, and have us both investigate **the same thing** without exchanging screenshots or trying to reconstruct which version we meant.

[Hot Skillet](../hotskillet/README.md) is a context runtime we're designing for agents. [A missing header](../hotskillet/HALO.md) gives us a way to try out the idea. Can an agent put a saved Halo revision, a compiler diagnostic and a paragraph from the manual together to explain why a project worked on one machine?

[Back to Softkitchen](../README.md) · [Kernel walkthrough](KERNEL.md) · [Kernel architecture](ARCHITECTURE.md)
