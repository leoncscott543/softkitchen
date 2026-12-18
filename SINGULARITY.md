# The Software Singularity

[Why Kitchen](KITCHEN.md) · [Softkitchen](README.md) · [Halo](halo/README.md) · [Kernel architecture](halo/ARCHITECTURE.md)

When does a program start running?

By the time I launch an executable, a great deal of software has already run to make it. While I'm using it, my agents can be running that machinery again, changing the very thing I have under my hands.

What if we drew the boundary of the runtime around **the product and the work of making it**?

That's the idea behind the Software Singularity. I want one real-time runtime in which a person shaping an experience and an agent working at the level of the machine's instruction set can both reach the same moment in the life of the product.

The interesting part is being able to change direction. Something I feel while using the product can send me all the way down to the machine. Something I discover about the machine can give me an idea for an experience I didn't know we could make.

## Where do I get hold of it?

I want to be able to grab a piece of software by the `2` it just printed and pull the whole project through it.

```text
Hello World ! 1+ 1 = 2
```

That sounds like a fairly ridiculous thing to want out of Hello World. But if an agent changes that number while I'm looking at it, I want to be able to point at the old one and ask, *what did you change?* I want us both to know exactly which `2` I meant.

## How we got here

I love low-level engineering. I also love that I can sit down at a terminal, type a few words and ask a machine to build another piece of software.

Consider the amount of computational insanity we've put behind the Enter key.

We figured out how to get reliable logical operations out of physical materials. We built machines that could remember a value, do arithmetic on it, and choose what to do next. We gave the instructions names. We wrote programs that could take other programs apart, reason about them, and put them back together as instructions for a particular machine.

An operating system lets a program ask for memory, open a file, and share a processor with a hundred other things. Inside that environment we build more runtimes. A shell can start a compiler. A build system can run a dozen compilers in parallel. An editor can ask the build system to do it again every time I save. Now I can ask an agent to change the program in English.

Every one of those abstractions bought us the freedom to forget something. I can work on the logic of a program for years without once having to care how its executable gets mapped into memory.

Then I change the logic, save the file, and the running program gives me the old answer.

Suddenly I want some of that detail back. The editor knows which bytes I saved. The compiler knew what became of my expression. The loader knew which image got mapped. The terminal got a line of text. **Who still knows how those facts belong to the same run?**

Today a lot of that work happens in the head of whoever is debugging the thing. We line up a screenshot, a terminal, a source file, a Git commit and a profiler, and try to remember which version was running when we saw it.

Now I can put agents to work on the code, the build, the tests and the interface at the same time. Each can finish a perfectly reasonable piece of work while my understanding of the product falls further behind. I think the feeling of disconnection is accurate. We've gotten very good at delegating the work. We still ask the human to piece the experience back together.

I want the freedom of a chef who can leave the kitchen in good hands, come back, taste one spoonful, and ask what happened to the sauce.

That's where I want to start working backward.

## What survived the trip down?

My first instinct was to go as low as I could. A custom instruction set? A compiler? A virtual machine? Surely if I could see every instruction the processor executed, I could explain that `2`.

Here is the interesting line in [our C program](hello-world/main.c).

```c
printf("Hello World ! 1+ 1 = %d\n", 1 + 1);
```

The two ones you can see on the screen are part of the label. The two ones that determined the answer sit outside the quotation marks. In a [separate inspection build](halo/KERNEL.md#where-did-the-addition-go), Clang had already worked out the answer by the time it emitted LLVM intermediate representation. It handed `printf` the integer `2`.

We tried [three small edits](canon/bounds.txt) on Windows. Each started from the original source.

| What we changed | What we saw | Did the executable's code section change? |
| --- | --- | --- |
| The first digit in the label | `9+ 1 = 2` | No |
| The arithmetic to `9 + 1` | `1+ 1 = 10` | Yes |
| The arithmetic to `2 + 0` | `1+ 1 = 2` | No |

In the first edit, the string changed in read-only data while all 89,600 bytes of the code section stayed identical. In the last edit, even the output was identical. Which expression did the author write? If all I kept was that code section and the answer, I've already thrown away the distinction I'm asking about.

**To work backward later, we have to preserve the connections on the way forward.**

That changed my mind about where to start. I'd build a small kernel in user space and give it a way to receive evidence from wherever one representation becomes another. Sometimes that's inside a compiler. Sometimes it's at a library boundary, or at the pipe where another process receives a byte. Halo has to be there before the first executable exists, and its memory has to outlive the last process.

## One project across many runtimes

I'm starting with the secondary runtimes we build inside an operating system. I mean the execution environments above the OS, from a native program with a C runtime to an application hosting a scripting engine and a collection of plug-ins. Each has its own way of naming things, scheduling work and keeping time.

Take our own [Rust supervisor](halo/cli.rs). To the shell, Halo is one command. Inside Halo, a save can lead to a compiler process, a candidate executable and a decision about whether to run it. Inside the C runtime, an integer becomes a sequence of bytes on a stream. The terminal turns one of those bytes into the character I read as `2`.

Suppose the file changes while the compiler is working. The output file may have a perfectly good name, a fresh timestamp and a successful exit status. Which source did the compiler actually read? Our first defense is to check the tree again before launching. Proving the answer would take a record of the actual inputs to that invocation. The time to collect it is while the handoff is happening.

So what does *one* mean here? The product can occupy many processes, memory spaces, and machines. Every layer can keep the machinery that lets it do its job. The unity I want is that a person or an agent can address the life of the product as one object, including the work that changes it.

The practical form of that object is a graph of data and operations, connected across representations and time. Index the path in both directions. Start with the `2` and find the build that printed it. Start with the build and find every run we observed it produce. Open either path and see the steps in between, including the places where we lost track.

This is where I think agents can help us close the distance they helped create. Give an agent one unfamiliar runtime and one small example. Ask it to build the adapter that preserves a handoff. We can test the adapter by changing one thing at a time and checking which connections survive.

## The kernel's vocabulary

These are the commitments I want Halo to keep. The libraries are choices we can revisit as we learn what the work costs.

| Question | Role in Halo | How we express it |
| --- | --- | --- |
| What words do we have? | Lexicon | The [data canon](canon/data.txt) names the things we know how to describe. |
| Which particular thing? | Identity | An immutable Data ID (DID) names a datum. A Functional PID (FPID) names an operation. A definition and each invocation get distinct identities. |
| What kind of thing is it? | Taxonomy | A function call is a kind of operation. A call into a plug-in is a more specific kind. |
| How do these things relate? | Ontology | The [connection canon](canon/connections.txt) defines what a relationship means, which way it runs and the context in which it holds. |
| Where does it live? | Physical substrate | Time-scoped aliases locate representations. Arrow columns and compressed Vortex segments are candidates for holding the records. |
| What changes with it? | Temporal algebra | DBSP-style incremental computation updates the affected answers as facts arrive or leave a view. |
| What brought it about? | Causal provenance | A recorded translation, handoff, dependency or intervention can explain an effect. Two nearby timestamps alone leave the question open. |
| How do we know? | Epistemology | Every claim carries its evidence. We distinguish observation, derivation, inference and simulation, and say where the trail ends. |
| What can we ask? | Semantic queries | A DataFusion sidecar can query the recorded meanings and relationships. Humans and agents can inspect the same answer. |
| What can we change? | Agency | The Halo Engine can build, run and compare alternatives. Authority to act is separate from permission to look. |

An address can change while a value keeps its identity. An address can also stay the same while an entirely different value moves in. The same principle applies to the storage of the graph itself. We should be able to move a record from a live buffer into compressed history without breaking a single reference to it.

Even the vocabulary lives in the graph. If we revise what we mean by a plug-in call, we should be able to find which definition an old measurement used and ask how the answer changes under the new one.

## Halo belongs inside the picture

> **Halo must be able to describe itself using the same primitives it uses to describe the product.**

Take [connection H12](canon/connections.txt). It says the digit we expect from formatting the integer corresponds to the byte we actually received at offset 21. How do we know? We read the C, worked out what it should print and compared it with the captured output. We never traced the instruction that wrote that byte.

Because H12 has its own DID, an observation can take H12 as input. A later correction can refer to it by name. Even the work Halo did to answer us can be timed and inspected. We can ask **how much did looking at the program change the program?** The observer gets a budget and a stopping point, just like any other work.

This is also why I want the semantic sidecar to be replaceable. If we turn it off, the product should keep running and Halo should keep recording the things we would otherwise lose. We can ask a better question tomorrow.

## A present we can change

I want to be able to hold a moment still while the software keeps evolving around it.

Imagine I keep the program that printed `2` running while an agent works on two changes. One changes the calculation to `9 + 1`. The other changes the label. A third draft won't even compile. All of them belong to this project.

What does the program print *now*? What did the other builds print when we tried them? What do we expect an untested edit to do? The first question depends on which version we chose. The second needs a history of observations. The third is a prediction we can go test.

If I ask Halo to keep the current answer on screen, a failed build should change the diagnostics and leave the answer alone. Selecting a verified build that prints `10` should replace the answer in one step. That's the job of [incremental computation](halo/ARCHITECTURE.md#incremental-views). Explaining the change takes us back through the build to the expression that produced it.

Choosing one adds a new event to the history. Changing your mind adds another. The [law of continuity](halo/ARCHITECTURE.md#the-law-of-continuity) is what lets us explore freely once we have something worth keeping.

Today [the terminal](halo/RELEASE.md) can watch a project, prepare a new run and keep a live process through a failed build. The canon gives us a worked example of the connections. The next proof is for Halo to preserve the path from one source snapshot through the actual build to one observed output, then let us walk it in both directions after the source has changed.

I want to point at yesterday's `2`, ask an agent how it got there and say, “Run that one again.”

I want that to be easy.
