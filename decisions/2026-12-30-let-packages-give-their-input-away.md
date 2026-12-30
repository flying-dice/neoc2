# Let packages give their input away

Date: 2026-12-30

## Status

Proposed

## Context

A native package can start a program with the stdin of its host, such as an editor or a shell. That program, or one that it leaves behind, can then read the answer to
[the question](../requirements/features/017-decide-what-a-script-may-reach.feature) of `neoc`. The lock for stdin of
[the earlier decision](2026-12-30-let-packages-share-the-program-with-their-host.md) does not know of it.

| Way | For | Against |
|---|---|---|
| **One more function of `neoc`, `share_input`** | A package says it once, before the program starts. It reads nothing, and a host chooses whether to offer it. | A package must use it. |
| Hold a `read_input` open while the program runs | Nothing new. | It takes input that is meant for the program, and it ends, while what the program left behind goes on. |
| A flush hook that says that it is not done | Nothing new, and `neoc` then does not ask. | The hook means something else, and each question would leave a thread behind if the hook hangs. |
| `neoc` asks each library, through one more symbol | The library knows what it has started. | The answer can change right after it, and it does not reach across libraries. |

## Decision

- **A package can have one more function of `neoc`: `share_input`.** It means: another program is about to get the stdin of this one. A package calls it before it starts such a program.
- It waits for a question that is being asked, and reads nothing. From its return on, the host asks nothing for the rest of the process, in any VM.
- It cannot be taken back. Calling it again does nothing more.
- Reads, as with `read_input` or `@neoc/stdio`, neither block it nor are blocked by it. So the question has a second lock, which only it and `share_input` take.
- `neoc` offers it. NeoCloud does not.

## Consequences

- Once it is called, a module that needs a question is refused. It has to be allowed with a flag, or was accepted before.
- A program that then does not start still counts.
- A library that starts such a program without saying so is still not seen, and neither is one that reads stdin by itself.
- `neoc` asks nothing once a script has made another VM. So there, only a host that does ask in several VMs has a question that
  `share_input` waits for.
- While a question is being asked, `share_input` holds up its whole VM, with all its coroutines, until somebody answers.
- `@lute/process` is linked into `neoc` and keeps its own mark for now, which it sets once the program has started.
