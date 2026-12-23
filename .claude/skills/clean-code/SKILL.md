---
name: clean-code
description: Clean-code audit of a change against eight principles (SRP, DRY, NAMING, COUPLING, DEAD, KISS, BOUNDARY, PANIC), with scored TODO markers for what remains. Must be run before every commit and before every push. Also use it to clear the markers one at a time.
---

# Clean code

A clean-code audit of a change. It finds violations of eight
principles, fixes what the change introduced, and tags the rest in place as scored markers that a later pass clears.

## When

- **Before every commit:** audit what you are about to commit (`git diff --cached`), and stage the fixes and markers that come out of it.
- **Before every push:** audit everything the branch changes against `main` (`git diff origin/main...HEAD`), because commits that are clean alone
  can repeat or contradict each other. Commit what comes out of it before you push. If you audited exactly this last, say so and do not repeat it.

Say in the merge request what it found.

## Proportionality

- More than 50 lines changed or more than 3 files touched: a full audit, one parallel sub-agent per principle where
  the agent supports it.
- Otherwise: one inline pass over the same principles.

Review the changed files and their immediate surroundings. Ignore test boilerplate, framework-mandated patterns and
pre-existing issues outside the diff.

## Principles

1. **SRP**: a function doing two jobs, a type with several reasons to change, I/O mixed with logic.
2. **DRY**: copy-pasted blocks, duplicated constants, near-identical functions, repeated conditionals, a fact restated
   from another system instead of imported.
3. **NAMING**: unclear or misleading names, generic names (`manager`, `handler`, `processor`, `util`), names that do
   not reveal intent.
4. **COUPLING**: concrete dependencies constructed inline, shared mutable state.
5. **DEAD**: unused functions, unreachable branches, defensive code nothing can reach, commented-out code, stale
   imports.
6. **KISS**: unnecessary complexity, over-engineered abstractions, premature generalisation. Ask five whys per
   finding; if it cannot be justified it is a violation.
7. **BOUNDARY**: coupling across a real seam: importing another context's internals, concrete signatures or wiring
   instead of contracts, binding to a remote node or version instead of its gateway, untranslated foreign models, or
   dependencies pointing toward the more volatile side.
8. **PANIC**: production aborts on reachable input: unchecked unwraps, indexing, overflow, or a live
   `unreachable`/`todo`. Error paths must propagate, fall back or guard.

UI changes add these checks: a level importing a higher level, business logic in an atom or
molecule, a state without a story, an interactive element without a test id, a test selecting by text or class.

## Gates on BOUNDARY and PANIC

- **BOUNDARY** needs a cross-system or cross-context call, a trust perimeter, or an actual or credibly imminent swap.
  Name the decision that can change independently; if there is none, do not flag it (that would itself be KISS).
- **PANIC** needs a named triggering input from external data, I/O, parsing, user files or the environment; otherwise
  do not flag it. Test code is exempt. An unwrap protected by an invariant established just above is safe; comment
  the invariant.

## Report and tag

Report each finding with file, line range, principle, description and a severity from 0 to 1. A score above 0.5
means that the finding is likely to mislead a reader or to cause a mistake later. With 0.5 or less, the code is
clear and right, and could only be a little nicer. For findings above 0.5, fix the violations this change introduced
now, and tag the remaining ones at the violation site in the language's comment syntax:

```
// TODO: clean-code - <score> - <SRP|DRY|NAMING|COUPLING|DEAD|KISS|BOUNDARY|PANIC>: <description>
```

When a finding is left on purpose, say why in the marker, so the next reader does not reopen the question:

```rust
// TODO: clean-code - 0.7 - NAMING: "adapter" names both the port implementations and the uploaded scripts; left as
// it is because renaming changes the public API, so it is its own change
```

## Clear the markers

Work the list down one marker per pass:

1. Find every `TODO: clean-code -` marker.
2. Pick the highest score. Skip a marker that was left on purpose, as long as its reason holds.
3. Fix it and remove the marker.
4. Run the checks of the package it touches.
5. Report what changed, where, and the score cleared, then stop.

Report "clean" when no marker scores above 0.5, except those left on purpose for a reason that still holds. List
those.
