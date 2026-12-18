# Run a project once

## Sub-features

A detected C project, an explicit foreground command and a custom watch.

## How to get to it (user POV)

Run `halo --once hello-world` with the executable you chose. Try `halo --once hello-world --exec python -c "print(42)"` for an explicit command. A custom watch omits `--once` and ends with Enter.

## Driving it with the terminal harness

Run `python -B .agents/skills/verify-halo/scripts/prove.py launch`. Expect the existing C example to print `Hello World ! 1+ 1 = 2`. The explicit command must receive the original arguments and standard input and return the child's exit status. Neither single runs nor custom watches should create a project document.

## Gotchas

The C compiler runs on the host. Receiving a nonzero exit code in the explicit-command case is part of the test. Record a missing compiler as a prerequisite failure.
