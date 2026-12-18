# Kitchen journal

[Why Kitchen](KITCHEN.md) · [The Software Singularity](SINGULARITY.md) · [Halo architecture](halo/ARCHITECTURE.md)

What were we talking about when we decided to do it this way?

Keep the conversations that help someone pick up the work. Add dated entries at the end. The architecture describes where we stand today. The journal leaves room for how we got here, the ideas we let go of and the questions we still like.

## 2026-12-15 · How we got here

*Looking back over the opening conversations.*

### Why a kitchen?

We started with the phrase *software factory*. It bothered us almost as soon as we said it. A taco truck and a fine dining restaurant can both make a meal someone remembers for years. What did the cook notice about the people who came to eat?

That question changed what we wanted from agents. Someone ought to be able to delegate every bit of prep and still know the product intimately. They should also be able to take over halfway through because they just had a better idea. That's the experience [Kitchen](KITCHEN.md) is trying to protect.

### What should feel immediate?

We considered a custom instruction set, a compiler and a VM. Then we asked what we wanted to do with the very first program. Point at the `2` in [Hello World](hello-world/main.c) and follow it back to the arithmetic. Point at the first `1` and discover it belongs to a label. Changing the label and changing the arithmetic are two different experiences.

In a [separate inspection build](halo/KERNEL.md#where-did-the-addition-go), Clang had already worked out the answer. An agent hunting for an addition at runtime could look forever. That's why the journey through the compiler matters. The machine performs the steps in order. A person ought to be able to start anywhere along the way.

### What does someone take home?

The request kept getting smaller. One thing to open. A guide inside it. One project file to carry away. Even the icon got simpler as we talked. The thing we liked was the light tracing a loop, with the desktop showing through the middle.

We tried the [project document](halo/ARCHITECTURE.md#the-project-document) with a real C project. Windows printed `2`. We took the document to Linux, changed the arithmetic and got `10`. Back on Windows we restored the original arithmetic and got `2`. The project kept its identity and all three source revisions. We could recover the files behind each result. We still can't select a printed character and inspect the compiler decision behind it.

## 2026-12-15 · How much does it cost to watch?

The conversation started with a question about fitting columns close together in memory. It ended with a bigger one. If one instruction executes a million times, how many times should we pay to connect it to the source?

We want to measure the effect of observation on the product from the first data kernel experiment. [Halo's memory design](halo/ARCHITECTURE.md#measure-the-cost-of-observation-from-the-first-prototype) now spells out the comparison.

We also untangled two meanings of *the same data*. Arrow and Vortex can share compatible bytes. A compressed representation may need different bytes, and some queries will need to decode them. The identity of the observation should survive both changes. We haven't chosen a permanent layout or a custom allocator.

**Where we left off.** Can we follow one observed event back to its build and source, then find the same event again from the source? Try it with repeated events and measure what the indexes cost. Keep the question of the printed `2` in sight.

## 2026-12-15 · What could a skill teach Hot Skillet to ask?

We tried [the missing header](hotskillet/HALO.md) again. This time the README said “I expect 2.” The program printed `17`. We restored the same Halo revision twice. One copy failed to build. In the other we supplied our own `build/portions.h` with `#define PORTIONS 2`. It built, ran and agreed with the README.

I'd have been tempted to call that fixed. Then I remembered the person who wanted their `17` back.

Could I write a skill once that asks “What did the original print? What traveled with it? What did we supply ourselves?” and let [Hot Skillet](hotskillet/README.md) find the records for whichever copy I'm pointing at? Try it again without the original run. Can the agent still explain the missing file and leave the old output an open question?

## 2026-12-15 · Who should do the thousand comparisons?

If I want to know which restored copies printed something different, why am I asking an agent to read a thousand build logs? I could ask the database to compare the runs. Now we have room to talk about the one that surprised us.

Our hunch is that we can go much further with a growing collection if Hot Skillet does that work and keeps related evidence together. At some point the most useful thing we could add might be a single observation nobody thought to save. [How much work can the query do?](hotskillet/EXPERIMENT.md#how-much-work-can-the-query-do) gives us a way to test where that point comes, and whether the model can actually use denser evidence.

## 2026-12-15 · What could I do while I'm still talking?

I point at a run and ask, “Why did this one change?” Halfway through the question I point at another run. Which one did I mean by *this*?

That's an interface I'd like to try on top of a fast data engine. Let me see which run we picked up together as soon as I say *this*. I can correct it while I'm still speaking. Keep preparing the comparison as I finish the question. [Measure](hotskillet/EXPERIMENT.md#keep-score) the time until I can see the selection and the time from my last word to a useful answer. Count the work we threw away when I changed my mind.

## 2026-12-15 · A digital twin of what I meant

The interesting thing about “actually, use the other one” is that I need the agent to remember my first choice to understand my second. If all we keep is my latest sentence, what does *other* mean?

We want [Hot Skillet alongside the model](hotskillet/RUNTIME.md#while-were-talking), keeping the conversation connected to the things we're talking about as we go. Can we let somebody see and correct that understanding as easily as they can point a second time?

## 2026-12-18 · The third launch

What does it mean to say a download works? On Windows Arm the native program ran every time. Our download ran twice. On the third try it stopped before it even reached the launcher. Filling out the Windows directory table let the same example start fifteen times in a row.

I want the agent who changes Halo to try the file I'll actually open. [Give the download its own check](halo/ARCHITECTURE.md#replacing-halo-itself), keep the last one around and let me follow either one back to the change that made it.

## 2026-12-18 · Half a copy

I saved a working program on Windows, broke it, fixed it and took just the document to Linux. All three revisions came along. What if I pull the drive out too soon?

A short copy could leave Halo waiting for more bytes. A copy missing an entire page could look neatly finished and still stop the reader. [Check how many pages the document expects](halo/ARCHITECTURE.md#replacing-halo-itself) while we have it open. If some are missing, leave it alone and tell me to copy the original again.

## 2026-12-18 · What would we borrow from a factory?

I'd like to be able to say “show me how you checked that” and try it myself. We're borrowing [a skills library](third_party/README.md) while we figure out what belongs in Kitchen. One useful idea is to keep the steps for trying each feature right beside the code.

Try [the watch check](.agents/skills/verify-halo/features/watch.md). Break a program while it's running. How do you know the one you can still hear is the one you started? Even a process ID can come around a second time.

## 2026-12-18 · Dinner for ten

What if we could keep a finger on one bit while the whole project changed around it?

We opened a directory, compiled [dinner for two](halo/fixtures/dinner/main.c) and pinned the instruction that passed the number to `printf`. We broke the build. When we fixed it for ten, the old instruction was still there. In this [recording](halo/media/halo-core.gif), the two instructions differ in bit 3 of their second byte. The program never had to run.

That changed where we want to start. [Start with the directory](halo/CORE.md), even when it's empty. Give the next observation a place in [one indexed pool](halo/ARCHITECTURE.md#5-design-memory-around-the-work). Let someone stop the view while the work continues. When another tool drops an object into the directory, keep the bytes and leave the question of [who made them](halo/ARCHITECTURE.md#3-preserve-transformations-while-they-happen) open.

We put [Rams's questions](AGENTS.md#before-every-task) at the start of every agent's work. One thing we could take away was the second index for a file small enough to fit in one block. A late read taught us to ask two different questions. Did we ever miss anything? What’s still missing now? [Measure what the machine actually touches](halo/MEASUREMENTS.md), including what it takes to draw the frame.

Once we opened the kitchen's own build directory, yesterday's work took every last byte. Where would today's first save go? Now the [opening scan leaves room](halo/MEASUREMENTS.md#a-save-during-the-opening-scan) and steps aside to let an edit through.

## 2026-12-18 · What came along for the ride?

I gave an agent a note. Would I expect that note to travel with the project? In a disposable example the note turned up both in Core and in a folder restored from one document. Git would have taken it too.

Keep [agent attachments out of new captures](halo/ARCHITECTURE.md#the-project-document). Leave the old revisions readable. A new rule about what to save today can't take a file out of a copy I handed someone yesterday.

## 2026-12-18 · What can you still tell me?

The note said “I still expect 2.” The program printed `10`. The copy wouldn't build. Take the compiler log away and I can still point to the missing header on the second line of `main.c`. I can't quote the compiler anymore. I never knew the contents of the header from those records.

We can [try both answers](hotskillet/HALO.md#try-both-answers) against one saved revision. Give each reader [only what it can use now](hotskillet/RUNTIME.md#give-another-agent-the-same-context). What happens when we have to take that same evidence away in the middle of a conversation?

## 2026-12-18 · What if the person reading stops?

An open terminal can be slower than the project it watches. We held a slice of the newest page and kept filling that very page from another thread. When the reader returned, the old bytes were still at the same address. [Give a reader its own index](halo/ARCHITECTURE.md#5-design-memory-around-the-work) and let it take its time. When an object decoder falls behind, keep the file and mark the missing explanation.

## 2026-12-18 · What could we see then?

I can hand you the exact file I was looking at. Can I also hand you the moment? We tried asking about a file and a compiler action just before we recorded the connection between them. Both were there. The answer to “who used this?” changed one row later.

Give a person and an agent [the same typed way to look](halo/ARCHITECTURE.md#reading-at-the-event-horizon). Keep the file, the moment and the connection distinct. How much of that moment could we still open after closing the project?

We saved a Core image, closed the reader and edited the file. A second process could still use the first reader's bookmark and ID to find the original bytes. That makes a useful handoff. Opening the folder afresh gives us a new history.

## 2026-12-18 · What can a bookmark tell a stranger?

We replayed ten Softkitchen revisions through Core. A fresh agent got [one bookmark](halo/ARCHITECTURE.md#reading-at-the-event-horizon) three revisions from the end. At first the client could not even discover the tools. Two missing cache fields stopped it before the first question.

With discovery fixed, the agent identified all 15 changed files and their earlier IDs where they existed. It could tell us how the reader changed. It missed Hot Skillet's role and spent 47 of 102 reads on lockfiles. What would have let it ask a smaller question?
