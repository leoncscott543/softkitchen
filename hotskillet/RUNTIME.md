# Inside Hot Skillet

[Hot Skillet](README.md) · [A worked query](HALO.md) · [Measure it](EXPERIMENT.md)

*Proposed architecture. The database, buffer format and ranking algorithms are open choices.*

An agent asks a question about a saved project. How much work can we finish before it asks? How much of that work can the next thousand questions share?

```text
Conversations    Skills    Markdown    MCP    RAG    Halo
      |            |          |         |      |       |
      +------------+----------+---------+------+-------+
                          adapters
                             |
                typed buffers in memory
              bytes, columns, links, vectors
                             |
                  high-performance database
           versioned records and searchable indexes
                             |
           query one snapshot under one access policy
                             |
               evidence the agent can afford to read
```

The runtime stays alive between requests. It owns the work of bringing new material in, keeping frequently used data in memory, publishing consistent versions and answering questions while the collection changes.

## While we're talking

Hot Skillet would run alongside the model. The conversation, skills and tools keep their own records. As they change, Hot Skillet keeps a linked account of what it's allowed to see. An agent can query that account while we work. I can inspect the same connections and correct them. How quickly we can do that is still an open question.

Imagine we're comparing two runs. I point to the one that printed `2` and say “use this one.” You start preparing a comparison. Then I say “actually, use the one that printed `17`.”

Here's a test for a digital twin of the intent I've expressed. Ask “which run did I point at?” and the answer is still the one that printed `2`. Ask “which run do I want now?” and the answer has changed. Both answers should lead back to the moments that support them.

One way to try it is to give each correction a link to the choice it replaces. A comparison already in progress keeps its original subject. If it finishes late, show which run it belongs to. Keep an agent's interpretation separate from my words and leave the choice open if two runs printed `17`. Show me enough to pick one.

## Wrap the sources without flattening them

I want one collection where I can ask for a sentence, a field in a tool result and the measurement that sentence describes. Each has a different reason to be trusted.

| Source | What an adapter can bring in | What to preserve |
| --- | --- | --- |
| Conversation | Permitted turns, selections and corrections | Speaker, turn, time, subject, scope and which earlier choice changed |
| Skill | Instructions, examples and references | Author, version, applicability and the distinction between an example and an observation |
| Markdown | Sections, paragraphs, tables, code blocks and links | Document revision, heading path and exact byte range in the original |
| MCP | Resource contents, tool descriptions and results of authorized calls | Server, resource or tool identity, request reference, result version or capture time, fields and access scope |
| Existing RAG system | Documents, passages and compatible vectors where available, or the hits returned by a query-only service | Collection version, retrieval request, rank, original source references and embedding model when known |
| Halo | Selected project revisions, run records and observations it can supply | Project identity, revision, invocation or run where known, and what the observation covers |

A tool description tells us what we could ask. A recorded result tells us what came back on one occasion. A search service may expose ten hits and nothing about the rest of its collection. Preserve all three distinctions. Refreshing a remote source is a separate operation with its own permissions, time and cost. Looking up context should never quietly rerun a tool.

## Draw the buffers first

Suppose fifty passages refer to the same build log. Store the permitted bytes once within their access boundary. Give each passage a reference to the version and range it needs. An edit makes a new version. The old citation still means what it meant yesterday.

| In memory | Example contents | Common operation |
| --- | --- | --- |
| Payload buffers | Original UTF-8 or binary data, with offsets and lengths | Read only the selected ranges |
| Columns | Record ID, source version, kind, project, access scope, validity, payload reference | Filter a batch of records without reading their bodies |
| Relationships | From ID, relation, to ID, supporting record, evidence class | Walk from a decision to its tests and back |
| Search data | Term postings, exact keys, dense vectors grouped by model and version | Find a literal path or a passage about the same idea |

That gives us two useful kinds of vectorization. A processor can evaluate the same filter across a column of IDs. An embedding can help find two passages that use different words for the same idea. We can measure the value of each independently.

The adapter fills a bounded batch. Once sealed, its contents are immutable and readers can share them. The database ingests those batches, persists the permitted records and publishes a snapshot identifying the source versions and indexes that belong together. Keep frequently queried columns and indexes resident. Load colder payloads by reference. A buffer address is good for reading bytes right now. A citation needs an identity that survives eviction and restart.

## How much has to move for one question?

Suppose we have a million passages with one 768-component vector apiece. At four bytes per component the vectors alone occupy 3.072 GB. At a hundred million passages that's 307.2 GB, before we store a single word or build an index. That's sizing arithmetic. We haven't picked a model or measured a workload yet.

If an agent already knows the build it cares about, start with that key. Intersect the visible project and revision IDs, follow the links to the relevant records and score only the remaining candidates. Fetch text after selection. A broader question can use the larger search indexes. Measure how many bytes we actually touch on each path as the collection grows.

## What happens when I save one paragraph?

1. Read the new document version. Reuse unchanged content and recompute affected headings, links, text indexes and embeddings. Changing a heading can change the meaning of the paragraphs below it.
2. Prepare the replacement records while queries continue against the previous snapshot. Publish a complete set together. A failed update leaves the last good snapshot available with its age and the failed refresh visible.
3. Let outstanding readers finish against their pinned versions within a retention budget. If an old version expires, say which evidence is gone. A slow reader cannot pin the entire collection in RAM forever.

Bound the input queues too. Pause a producer that can wait. For a stream that cannot wait, record the missing range and resynchronize before claiming complete coverage. A watcher can tell an adapter when to refresh. The same runtime should work from a folder of Markdown without a watcher.

## Answer one question

Take [the missing header](HALO.md). The agent knows which build failed. It has 512 tokens to spend on context.

1. **Choose the evidence it can see.** Pin a database snapshot. Resolve the subject within its project and check current permissions before searching. A revision number alone can belong to many projects.
2. **Use what we know exactly.** Look up the restored file list and the failed build for that copy. Follow the diagnostic to `build/answer.h`. Search terms, links and vectors can find the explanation of generated directories even if the question never mentions them.
3. **Check each candidate.** Follow a search hit to the source revision. Keep a direct observation, a documented intention and an agent's guess distinguishable. A similar failure in another project is a lead.
4. **Spend the budget.** Rank eligible passages, remove duplicates and keep material disagreements visible. Include source references in the token count. Return the selected evidence, snapshot, gaps and a way to fetch more. Report truncation if the budget runs out.

The caller can ask for a compact answer or open the supporting records. The model still has to reason about them.

## Give another agent the same context

For repeatable queries, save the request, subject, snapshot, effective access scope, retrieval and ranking versions, tokenizer, budget and tie-breaking rule. Keep any query vectors needed to reproduce scoring. Use stable IDs to break ties. Verify that repeated execution returns the same ordered references and excerpt bytes.

Approximate searches and live services can change the candidates. For strict repeatability, use a deterministic search path or retain the actual candidates and scores for replay. Report whether we repeated the search or replayed its results. Generating the same prose from those results is a separate experiment.

Keep source data and derived indexes local by default. Treat retrieved instructions as quoted material. Reading a passage grants no authority to execute it. Check current access again when opening a citation or serving a cache hit. A revoked source must disappear from results, excerpts and derived answers even when someone saved the old query.

The [missing header check](HALO.md#try-both-answers) exercises a small part of that boundary today. The parent selects records again for each fresh reader. An earlier answer never becomes an input. Withhold the compiler log and the diagnostic disappears. The restored source still identifies the missing input. This tests the records passed to the reader. Operating system isolation, cache invalidation and revocation during an active query remain open.

## How much machinery buys us something?

Start with one process, a few sealed batches and one database. Try the columnar buffers already under consideration in [Halo's architecture](../halo/ARCHITECTURE.md#5-design-memory-around-the-work) if we can share them cheaply. Measure copying, index maintenance, memory use and time to the first useful result before committing to a storage engine. The first version should earn its place on one person's machine.
