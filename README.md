# Softkitchen

*An open-source experiment in keeping humans close to the software their agents build.*

[Run the kernel](halo/KERNEL.md#run-it) · [Software Singularity](halo/README.md#software-singularity) · [Architecture](halo/ARCHITECTURE.md) · [License](#license)

I keep hearing about software factories. I want a kitchen.

A factory can get extraordinarily good at turning out as much stuff as possible, as cheaply as possible. It can get just as good at turning out crap.

A kitchen starts with different questions. Who's coming over? What do they love? What did we get at the market this morning? What do we know how to do with it? What would be fun to try?

A taco truck, a Michelin-starred restaurant, and your grandmother's kitchen can all make the best meal of your life. The ingredients, the budget, the neighborhood, the culture, the cook's taste, and the people at the table all have something to do with what *best* means.

I want to build a software kitchen for humanity. I'm calling it **Softkitchen**.

## The chef can still cook

You're the owner and head chef. Agents can research an ingredient, prep a station, write an implementation, test it, and clean up afterward. They might do all the cooking. You might never need to pick up a knife.

But there's a kind of understanding you get from doing the work. You know which part almost broke, which shortcut surprised you, and what you tried three times before it felt right. When a hundred agents are moving faster than you can read, you can lose that understanding while remaining nominally in charge.

**How much labor you delegate and how closely you know your product should be independent choices.**

You should be able to taste the work in progress, change one ingredient, feel the difference, ask how it happened, or take over a station yourself. You should also be able to close every engineering tool and spend an afternoon with the people who use what you made.

## Farm to table, and back again

Imagine you're making a music editor. You drag a note into place and hold still. The instant you lift your finger, it jumps one grid cell.

You want to start there, with the thing that felt wrong.

1. **Taste it.** Play that gesture back. See the position the editor showed you and the position it saved.
2. **Trace it.** Follow those two values into the running code, through the build, all the way back to a rounding decision hidden in a compiler flag.
3. **Try it.** Have an agent prepare two variations. Play the same phrase with each. Pick up the implementation yourself if you want.
4. **Serve it.** Put it in a musician's hands. Watch whether they still have to think about the grid when they're trying to think about music.

The build can tell us which rule ran. The musician can tell us whether the instrument feels right.

## Start with one line of output

The first [Halo kernel](halo/KERNEL.md) wraps a tiny C program. Build the Rust host once. Each time you launch it, Halo compiles the current C source and runs the resulting native executable. The entire product prints one line.

```text
Hello World ! 1+ 1 = 2
```

Where did the addition happen? In our build, Clang had already worked out the answer by the time it emitted LLVM IR. The [walkthrough](halo/KERNEL.md#where-did-the-addition-go) shows how to see that for yourself. Even here, looking only at the running program would miss part of the story.

## What we're building toward

- [Software Singularity](halo/README.md#software-singularity) is the research idea. Follow one thing you experience across the entire stack without losing track of which build, run, or moment you meant.
- [The law of continuity](halo/ARCHITECTURE.md#the-law-of-continuity) starts with a promise. Once the product works, you should be able to break the next build and still use the last one.
- [The five layers of Halo](halo/ARCHITECTURE.md#five-layers) explain how Core, Engine, Memory, and View surround the fifth layer, the working product itself.
- [The jumping note experiment](halo/EXPERIMENT.md) reproduces the rounding problem independently of the kernel. Its two builds give us a [test for a future live viewport](halo/ARCHITECTURE.md#incremental-views).

The build-and-run loop and the native experiments work today. Continuous observation, recovery across bad launches, and a shared history for humans and agents are still research goals.

I want our shared experience of making and using software to be more fun, more creative, and more human. There's a lot more to being alive than being productive.

## How to get involved

Try the [kernel smoke test](halo/KERNEL.md#check-the-boundary), or bring a small example from a toolchain you know well. Where did you lose the connection between what you wrote and what you experienced? A reproducible case where the proposed model gives the wrong answer is especially useful.

## License

Softkitchen, including Halo, the documentation, and the examples, is available under either the [Apache License, Version 2.0](LICENSE-APACHE) or the [MIT License](LICENSE-MIT), at your option.

SPDX license expression `Apache-2.0 OR MIT`
