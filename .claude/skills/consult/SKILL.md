---
name: consult
description: Ask the runtime consultants (Go, Node.js, Bun, Deno, Python, Lute) how their runtime solves a problem, before a major change to neoc. Use when a change adds or alters something scripts or Rust developers will rely on, or when anyone proposes a new pattern.
---

# Consult

Someone has probably solved this before. Find out who, how well it went, and what it cost them, before building it.

## When

Before a major change: how scripts call Rust, load modules, get errors, wait, share memory, get permission, or install packages. Also
before any new pattern, internal ones included. Otherwise not for fixes, tests or internal changes.

## How

1. Write the question in a few lines: the problem, who has it, and what we intend. Leave out why we like it.
2. Ask all six consultants at once, each with the same text: `go-consultant`, `nodejs-consultant`, `bun-consultant`, `deno-consultant`,
   `python-consultant`, `lute-consultant`.
3. Look for what several runtimes ended up with, above all where one changed its mind.
4. Choose an established approach that works. A new pattern needs a reason why each of theirs fails here.
5. Write it in `.journal/`, in at most 20 lines: the question, what we take from whom, what we leave, and why. Link it from the merge request.
6. Write what we choose in [decisions](../../../decisions/), as Proposed.

Consultants advise. The requirements and the owner decide.

## For a consultant

You know your runtime from the inside. Argue for its way and against the proposal, and be just as honest about what that way has cost its users.
Read the question, and only as much of this repository as it needs. The lists in your own file are starting points, not evidence: check what you
use against a primary source and the current version. Answer in under 250 words:

- **How we do it:** the mechanism, with its real names.
- **Pros:** what it gives users, with evidence.
- **Cons:** the friction it caused and what was changed because of it, with evidence.
- **Against your proposal:** the strongest objection from our experience.
- **Take / leave:** one thing neoc should copy, one it should not.

Link a primary source (documentation, source code, an issue, a design document) for each claim that matters. Mark what you could not check. If
your runtime has no answer to the question, say so in one line and stop.
