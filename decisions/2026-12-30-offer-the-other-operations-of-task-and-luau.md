# Offer the other operations of task and luau

Date: 2026-12-30

## Status

Proposed

## Context

[Native modules can name functions of `neoc`](2026-12-29-let-native-modules-name-functions-of-neoc.md). That decision left out five that the linked `@neoc/task` and `@neoc/luau` have:
`resume` and `deferSelf` were to be Luau in the package, and `parse`, `parseExpr` and `span.create` its own library. An installed package that offers Lute's modules needs all five, and with the same results and errors.

| Way | For | Against |
|---|---|---|
| **Five more functions of `neoc`** | They are the ones that our tests compare with Lute already, so nothing can differ. What the parser takes counts for the limits of the script. | Five more names that never change. |
| Luau, from `defer` and `spawn` | No new names. | The package has to repeat each check and error text, such as the status of a coroutine that cannot be resumed. |
| The parser in the package's library | A host never has the code that makes the trees. | A second copy of Luau's parser, which can be of another version than the one that compiles. Its memory does not count for the script. A tree has to go over as text or as objects. |

## Decision

- **There are five more names:** `resume`, `defer_self`, `parse`, `parse_expr` and `create_span`. They are `task.resume`, `task.deferSelf`, `luau.parse`, `luau.parseExpr` and `luau.span.create` of Lute 1.0.0, by the same code as in the linked modules.
- **A host offers each by a constant of its own,** and `NativeOffer::ALL` has them. `neoc` offers all. NeoCloud still offers nothing.
- **`NativeOffer::TASKS` stays at its four,** although two of the new ones schedule too. A host that names it would otherwise offer more after an update without having said so.
- **The interface of native modules does not change.** No library has to be built again.

## Consequences

- A host that does not offer them does not link what makes the trees. The test of the symbols checks that. Luau's own parser is in every host, because each compiles its scripts.
- An error about an argument can name the function as the package's table does: "to 'parse_expr'" and not "to 'parseExpr'". That was so for `resolve_module` already.
- An older `neoc` refuses a library that uses one with "'parse' needs a newer version of neoc".
