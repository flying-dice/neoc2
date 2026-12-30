# Let packages share the program with their host

Date: 2026-12-30

## Status

Proposed

## Context

A native package runs inside of the program of its host, and shares its stdin, its stdout and its end. Three things went wrong there. What a library writes can come out before what the
script printed earlier, which waits in C's buffer. A library that ends the process loses that buffer, and what other libraries still have on the way. And a library that reads stdin can get
the answer to [the question](../requirements/features/017-decide-what-a-script-may-reach.feature) of `neoc`, which only knew of reads of `@neoc/stdio`.

A [library never calls `neoc`](2026-12-25-let-native-modules-only-describe-themselves.md). So what a package needs comes to it as [functions of `neoc`](2026-12-29-let-native-modules-name-functions-of-neoc.md),
and what `neoc` needs of a library comes as a symbol that it calls.

| Way | For | Against |
|---|---|---|
| **Three functions of `neoc`, and an optional symbol of the library** | Nothing that exists changes, and a host [chooses](2026-12-29-let-a-host-choose-what-it-offers-to-native-modules.md) what it offers. The library still calls nothing. | A package must use them. A library that reads stdin by itself is not seen. |
| The library gets functions of the host when it is loaded | It could flush and read from Rust. | It breaks what the owner has accepted: a library never calls `neoc`. |
| Rules for authors only | No code. | A library can only write out C's buffer if it shares the C library of its host, and it cannot keep a question safe. |
| `neoc` reads and writes for the library | All goes through one place. | Each byte would cross the interface, and a library that draws on a terminal needs the terminal itself. |

## Decision

- **A package can have three more functions of `neoc`: `flush_output`, `exit` and `read_input`.** `flush_output` writes out C's buffer and Rust's stdout. `exit` ends the program and never
  returns. `read_input` waits for up to 64 KiB of stdin while other coroutines go on.
- **`luau-vm` has the generic parts:** one lock for stdin, `end_program`, and the offers. `@neoc/stdio`, `typeofModule`, the question and `read_input` take that one lock. So while a package reads,
  `neoc` refuses to ask, and while it asks, nothing reads. A `read_input` counts from its call on, also before a thread runs it.
  What `@neoc/stdio` does stays as it is, so its read counts once it has begun.
- **`neoc` gives `exit` its own work first:** it writes out its errors and closes the files of `@lute/fs`, and then ends the process as every host does.
- **A library can have a fourth symbol, `neoc_module_flush_v1`.** It writes out what the library had queued, within a time limit, and says whether all of it is out.
  `export!(module, flush: function)` makes it.
- **`neoc` calls the hooks before the program ends, and before it asks.** All at once, each on a thread of its own, with 2 seconds for all together. A library that takes longer holds up nothing:
  at the end, its text can be lost, and at a question, the answer is no.
- **NeoCloud offers none of the three.** Its apps have no program of their own.

Nothing that exists changes:

| Library | `neoc` | What happens |
|---|---|---|
| without the symbol | with this change | As before. Without any hook, `neoc` starts no thread and waits for nothing. |
| with the symbol | older | As before: that `neoc` does not look for the symbol. |
| with one of the three functions | older | It refuses the module: "needs a newer version of neoc". |

## Consequences

- A host that offers `exit` lets a module end it. So a server offers none of this.
- A hook that does not return keeps its thread for as long as the process runs. One more is left behind for each further time that `neoc` calls it.
- A hook that unwinds ends the process. `export!` catches a panic of the author's function, which then counts as not done.
- Nothing calls a hook if the process ends otherwise: by a signal, by a reader of stdout that is gone, or by an abort.
- If the coroutine of a `read_input` is closed, the read goes on, and what it gets is lost, as for `@neoc/stdio`.
- **What stays open:** the lock only knows of who reads through `neoc`. A library that reads stdin by itself, or a program that a library starts with the same stdin, can get the answer to a question.
  The permission for a native module already lets it do what a program can, so this is about mistakes, and not about a library that means harm.
  A package can now [say that another program gets its input](2026-12-30-let-packages-give-their-input-away.md).
