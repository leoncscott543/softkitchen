# A question for Halo

[Hot Skillet](README.md) · [Inside the runtime](RUNTIME.md) · [Halo](../halo/README.md) · [Test the hypothesis](EXPERIMENT.md)

> It printed `10` on my machine. Why won't this copy even build?

I'd like to point an agent at the failed build and ask that question once. Three pieces of context make a pretty good answer. They live in three different places.

## Try both answers

Use Python 3.11+, Clang and a trusted [Halo download](../README.md#try-halo). From the repository root, substitute the path to the executable on your machine.

```sh
python -B scripts/missing_input.py ./Halo.exe
python -B scripts/missing_input.py ./Halo.exe --with-log
```

Each invocation makes its own disposable C project, watches two README edits, restores revision three and tries to compile it. It then removes the project and starts two fresh readers. Each reader gets the restored files, the reported change, the earlier output and the identity of this attempt. The first also gets the failed build log. The second has to explain the missing header without it.

By default you see the second answer. Add `--with-log` to see the first, or `--json` to inspect the fields. The [check](../scripts/missing_input.py) compares both answers from the **same** attempt. Only the compiler diagnostic should disappear. The original contents stay unknown in both.

The [reader](explain.py) recognizes one missing quoted include in this example. It reads its input from standard input. This exercises the choice of evidence with a deterministic program. The language model, retrieval service, permission system and shared cache described below are still design work.

## What the agent gets

Here's a proposed Hot Skillet query. The subject identifies the project, the saved revision and the particular attempt to build the restored copy. Two people could restore the same revision and get different results.

```python
context = skillet.query("Why won't this copy build?", subject=failed_build, max_tokens=512)
```

| How the context could arrive | What to return | What it establishes |
| --- | --- | --- |
| A RAG search finds the [failed build log](#take-the-project-home) | Clang stopped at `main.c:2` with `'build/answer.h' file not found` | This attempt couldn't find an input |
| A saved MCP result lists the [restored files](#take-the-project-home) | `main.c` and `README.md` | The copy lacks that header |
| Indexed Markdown explains [what travels with Halo](../halo/RELEASE.md#what-travels-with-you) | Halo skips common generated directories. The [watcher](../halo/supervisor/watch.rs) names `build/` explicitly. | The omission agrees with the capture rules |

The facts come from the experiment below and the linked sources. The MCP and RAG routes illustrate how an adapter could supply them. We ran the experiment directly with Halo.

A useful answer would be short.

> Your copy is missing `build/answer.h`. Halo skips the directory it lived in. Recover the header from the original project or find the step that generates it. These three records don't tell us what was inside.

Now ask what value to put in the header. An agent might find “I still expect 2” in the README and `10` in the terminal. Both are worth returning. One is an expectation. The other is an observation. Neither gives us the original file.

If we then let the agent read the experimenter's notes below, it can tell us which definition we wrote. That's a different answer because we gave it a new source. **Changing which evidence the agent can see should change what it is willing to claim.**

## Try it

Build Halo with `cargo build --locked --release` from the repository root. Below, `halo` means that executable, `target/release/halo` or `target\release\halo.exe` on Windows. Use its absolute path if you change directories.

In a fresh directory called `answer`, make these three files. Use plain text and save each edit in place.

**`main.c`**

```c
#include <stdio.h>
#include "build/answer.h"

int main(void) {
    printf("%d\n", ANSWER);
    return 0;
}
```

**`build/answer.h`**

```c
#define ANSWER 2
```

**`README.md`**

```md
# Answer
```

Run `halo answer` from the parent directory. Wait for the program to exit and Halo to resume watching between edits. Leave `main.c` alone.

| Step | What we did | What Halo reported as changed | What the program printed |
| --- | --- | --- | --- |
| 1 | Started Halo | Initial build | `2` |
| 2 | Added “Expect 2.” to the README | `README.md` | `2` |
| 3 | Changed the header to `#define ANSWER 10` and waited two seconds | No new terminal output in that interval | No new run observed |
| 4 | Replaced the sentence with “I still expect 2.” | `README.md` | `10` |

These are observations from a temporary project on Windows x86-64 with Halo 0.1.0 and Clang 22.1.8. We wrote the header ourselves to stand in for a generator. The terminal reported two files at each build. The same path triggered both rebuilds.

## Take the project home

Press Enter to stop Halo. From the same parent directory, restore the third saved revision into a new directory.

```sh
halo --history answer/answer.halo
halo --restore answer/answer.halo recovered 3
halo --once recovered
```

All three saved revisions said `launched`. The restored directory contained `main.c` and `README.md`. Clang stopped at line 2 with `'build/answer.h' file not found`.

Make `recovered/build/answer.h` with the original definition and run `halo --once recovered` again. We got `2`. Change just that definition to `10` and repeat. We got `10`. The README still said “I still expect 2.”

**The same restored files supported both answers.** We could choose between them because we knew what to put back. Someone carrying only the saved project would have to guess.

## Two builds with the same list of inputs

For a separate check, open a terminal in the restored directory with Clang available. Run this with each definition of `ANSWER`, then inspect `build/inputs.d` and run the resulting executable each time.

```sh
clang -std=c17 -MMD -MF build/inputs.d main.c -o build/check.exe
```

Both builds produced the same dependency line on Windows.

```text
build/check.exe: main.c build\answer.h
```

One executable printed `2`. The other printed `10`. A dependency list lets an agent find a missing path. Identifying its contents takes more evidence. These inspection builds have their own history.

## What should the two projects share?

Halo owns its [project history](../halo/store.rs) and decides what to build and run. Hot Skillet could index the evidence Halo makes available alongside design notes, other tools and previous investigations. An agent should be able to open a citation back in Halo and land on the same project and revision even after another save.

In [Halo's vocabulary](../canon/connections.txt), the README edit **triggers** the build. The header is an **input**. Keep both relationships in the graph. A search for “what changed?” can lead to either of them. A question about which bytes went into the original build still has to stop where the evidence runs out.

Here's a test for the integration. Give the agent only the three sources in the table and the restored files. Keep this walkthrough and other copies of the diagnostic out of the collection. Revoke access to the log and ask again in a fresh conversation. Hot Skillet should still return `main.c` and the file list, enough to spot the missing header. It should supply no compiler quote, even from a cached result.
