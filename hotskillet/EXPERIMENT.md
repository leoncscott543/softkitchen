# Is the next page worth writing?

[Hot Skillet](README.md) · [Runtime design](RUNTIME.md) · [First example](HALO.md)

I'd like the thousandth useful page we give an agent to buy us about as much improvement in its work as the tenth. I'd also like to keep having a conversation with it while we find out.

That's a hypothesis. We have a [small case we can reproduce with Halo](HALO.md). We have no Hot Skillet performance numbers yet.

## Start with one decision

Someone reports a broken build after moving a project. An agent proposes including the entire `build/` directory in every saved project. Would you ship that change?

Try giving the agent a little more of the story each time. Start a fresh conversation for each trial. Give it the same question, the same model and the same allowance for input and output tokens. Keep these pages and the answer key out of the searchable collection.

| Add this evidence | What a good answer can now say |
| --- | --- |
| The restored `main.c`, README and complete file list | The source includes a header missing from this copy. The author's expected answer is recorded. |
| The failed build log | The compiler actually stopped at that include. |
| The matching Halo manual and directory exclusion rule | The omission follows the project's capture rules. A targeted way to recover required inputs is worth testing. |
| The earlier terminal output and the two reconstruction trials | An identical saved tree can support different outputs depending on the header. Guessing a replacement from the README is unsafe. |
| The author's record of writing the header | We can report the definition the author says they wrote. We still lack a trace of the compiler reading those bytes. |

Ask the agent to recommend a change and a way to tell if it worked. A good design should recover the required input, leave unrelated generated files out of the saved copy and let the user inspect what would travel. Try restoring in an empty directory and building there. Score the reasoning and the outcome separately.

Then take one supporting record away. Does the agent narrow its claim, or does a confident sentence survive the loss of its only source?

## Grow two different things

**Available context** is all the material the caller can search at the chosen snapshot. **Delivered context** is the material the model actually reads. Record both. Count all retrieval rounds, including repeated tool output.

| Trial | Change | Hold fixed | What we'll learn |
| --- | --- | --- | --- |
| More useful material | Add equal-sized batches of relevant, independently reviewed evidence | Tasks and delivered token budget | How much quality each batch buys |
| A bigger collection | Add unrelated projects, duplicates, old versions and plausible contradictions at 1×, 2×, 4× and 8× the starting size | Useful evidence and delivered token budget | How easily we lose the right answer in a crowd |
| More room to read | Vary the delivered token budget | Collection, questions and model | How much of the gain depends on sending more text |
| More agents | Increase simultaneous readers and edit sources during queries | Per-agent workload and machine | Whether shared work saves time and money under load |

Use a fixed set of unseen tasks across several projects. Include finding an exact value, explaining a regression, choosing a design and recognizing an unanswerable question. Decide which evidence matters before running the trials. Vary the order in which useful batches arrive so a particularly good first page doesn't decide the result.

Compare direct file and tool searches, an existing RAG setup and Hot Skillet on the same permitted source versions. Record model, settings, hardware and software versions. Repeat each trial. Separate a cold start, a warm query, a cache hit and the first query after an edit.

## How much work can the query do?

Suppose I ask whether any restored copy built successfully and printed a different answer from its original. With a thousand pairs of runs, I'd like to pay for a thousand comparisons once in the query engine. I'd like the agent to read the count, the exceptions and what we couldn't compare. Let me open either run behind a comparison.

There are two bets here. We might examine far more runs while sending the model the same amount of text. We might also be able to put more useful facts in front of the model before its answers start getting worse. The first could work beautifully even if the second fails.

1. **Grow the history.** Add matching pairs while keeping the exceptions fixed. Include a successful restore whose original output is missing. Compare raw logs with a query that pairs runs, compares outputs and reports gaps. Hold the token allowance fixed. Count missed exceptions, false matches and cases where missing evidence passes for agreement.
2. **Grow what the model has to read.** Give it the same handpicked facts as excerpts, compact rows and rows grouped by original run. Keep identities, disagreements, gaps and citations in every version. Increase the number of relevant comparisons in each format. Record actual tokens and the number of comparisons the model handles correctly. Does grouping help even when the words are identical?

If an extra thousand copies tell us nothing new, try adding one missing original output. How much does that one observation buy us?

## Keep score

| Question | Measurements |
| --- | --- |
| Did the work improve? | Fraction of tasks solved with valid support, tests passed, unsupported claims and appropriate admissions of uncertainty. Use a blind review with a written rubric for design choices. |
| Did we retrieve the right material? | Required evidence found within budget, wrong revisions selected and citations that resolve to the claimed passages. Give the model the handpicked evidence too, to separate retrieval errors from reasoning errors. |
| Did we keep up? | Median and p95 time to get context, time to first model token and time to a usable answer. Also measure how long a source edit takes to become searchable. |
| Can we repeat it? | Fraction of identical requests returning the same ordered source versions, ranges and bytes. Rerun with the answer cache disabled. Record replays separately. |
| What did it cost? | Peak resident memory, database size, indexing and refresh work, remote calls, tokens and total cost per correctly solved task. Spread setup costs over the queries that actually used them. |

Plot task quality against available context at each fixed delivery budget. Beside it, plot p95 latency and cost per correct task over the same range. Show how much the scores vary across trials. Agree on an acceptable slowdown for the intended interaction before looking at results.

**Look at the gain from each equal addition.** Similar positive gains over a stated range would support the linear hypothesis there. A flat section, a falling score or an expensive jump in latency is worth publishing too. If the extra pages stop helping, we want to know whether we failed to find them, ran out of room to show them, or the model read them and still got the decision wrong.
