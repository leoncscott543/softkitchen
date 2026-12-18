# Carry a source history

## Sub-features

Create a document after a successful launch, move it, inspect history, restore a revision and reject damaged data.

## How to get to it (user POV)

Use a disposable project. Stop its watch with Enter before copying the new `.halo` file to an empty directory. Try `halo --history project.halo`, then `halo --restore project.halo recovered 1` with a fresh destination. Open a trusted document to resume.

## Driving it with the terminal harness

Run `python -B .agents/skills/verify-halo/scripts/prove.py history`. The first failed launch must leave no document. The successful launch creates one. The moved copy must restore the recorded source and keep both the synthetic configuration and nested agent attachment out. A damaged record must remain untouched and cannot start the adjacent project.

## Gotchas

Recorded source is unencrypted. Never attach the document as evidence. A restored project may still depend on tools or generated files that did not travel with it.
