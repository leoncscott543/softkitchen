# Hot Skillet

*A runtime and high-performance data wrapper for agent context.*

[Why Kitchen](../KITCHEN.md) · [Inside the runtime](RUNTIME.md) · [A question for Halo](HALO.md) · [How we'll test it](EXPERIMENT.md)

How much better would my agent be at engineering this product if I sat down and wrote a really good explanation of how it works?

I'm willing to spend an afternoon on that. I'd like to know if the next hundred afternoons are worth it too.

Humans grep by skimming. So do a lot of our agents. I'll watch an agent open six files, search for a phrase, go ask another piece of software a question, read half of what comes back and finally find the paragraph I wrote for exactly this occasion.

Then I open another conversation and get to watch it do the whole damn thing again.

**What if we did the expensive work of getting context ready once, and every agent in the kitchen could query it?**

I want that conversation to be part of the context too. When I say “try the other one,” can the agent find the two runs we were just comparing? I'd like to [see which one it picked](RUNTIME.md#while-were-talking) in time to change my mind.

## What goes in the skillet?

All the Markdown we've written. The conversations we choose to share and the skills we've taught our agents. Resources and results available through the Model Context Protocol (MCP). The collections and retrievers we already use for retrieval-augmented generation (RAG). Source, decisions, measurements, build records and whatever else helps us understand the work.

I want one collection that spans all those sources. Bring the data we have permission to use together in high-performance in-memory buffers. Feed those buffers into a database built to query the whole collection. Keep the words, the vectors, the relationships and the way back to the original side by side.

I'd like writing a paragraph in Markdown to be enough to contribute to an indexed knowledge graph. I should be able to correct it by editing the same paragraph.

## What comes out?

Imagine an agent helping someone open a [Halo](../halo/README.md) project on another machine. Here's the call I'd like it to make.

```python
context = skillet.query("Why won't this copy build?", subject=failed_build, max_tokens=512)
```

Give it the line where the compiler stopped, the list of files that came across and the passage explaining which files Halo leaves behind. Let it open any of the three and check. [We made a small project](HALO.md) where the difference between a good answer and a very convincing bad one is a single missing header.

| What we want | What the agent should experience |
| --- | --- |
| Speed | Ask in the middle of a thought. The common query can finish from data already here. |
| Determinism | Hand another agent the same question and snapshot and get the same evidence in the same order, given the same access and query settings. |
| Low cost | A hundred agents can share the work of reading, parsing, linking and indexing a source. Each spends tokens on the parts it needs. |
| Accuracy | Open the exact passage or record behind a claim. See when two sources disagree or the answer is missing. |

## The bet

I want to get as close as we can to a **linear relationship between the amount of useful context available to an agent and the quality of its inference**, over as wide a range as we can, with very little change in how long we wait.

There are two different sizes in that sentence. How much can the agent draw on? How much does the model have to read to answer this particular question? I'd love to grow the first by orders of magnitude while barely moving the second.

[The experiment](EXPERIMENT.md) is about finding the slope, the cost and the point where the next good page stops helping. If the agent finds the right paragraph in a millisecond and still makes the wrong design decision, we've got more cooking to do.

## Where we are

Hot Skillet is a project in [Softkitchen](../README.md). This directory holds the design and a reproducible Halo example. The query above is a sketch. We still have to build the runtime, measure it and find out how much of it Halo needs.
