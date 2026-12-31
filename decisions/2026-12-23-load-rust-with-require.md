# Load Rust with require

Date: 2026-12-23

## Status

Accepted

## Context

The core registers functions as globals. Names will collide once whole crates are offered.

Lute uses `require`, with types in separate files that are written by hand. They [drift](https://github.com/luau-lang/lute/pull/459).

## Decision

Scripts load Rust modules with `require`, as in `require("@rust/std")`. The Luau types are generated from the same Rust signatures as the module.

What it means for a script is in [the feature](https://github.com/flying-dice/neoc2/blob/9b364e3d47ab94dfc8e693cd0850bf454da17938/requirements/features/005-use-rusts-standard-library.feature).

## Consequences

- Editors can check a script against the real functions.
- A module costs nothing until a script asks for it.
- The program that embeds neoc can still register globals.
