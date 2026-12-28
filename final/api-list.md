# Lute 1.0.0's API in neoc

Draft of 2026-12-27. "Compared" means that the same script ran in Lute 1.0.0 and in neoc, on Linux x86-64, and the results were put side by side.

## Modules of `@lute`

| Module | Functions and values | Types | Compared | Comes with |
| --- | --- | --- | --- | --- |
| crypto | digest, hash.md5, hash.sha1, hash.sha256, hash.sha512, hash.blake2b256, secretbox.keygen, secretbox.seal, secretbox.open, password.hash, password.verify | Hash, SecretBox | yes | on main |
| fs | open, read, write, close, remove, stat, type, mkdir, link, symlink, exists, listdir, rmdir | FileHandle, FileType, HandleMode, FileMetadata, DirectoryEntry | yes | on main |
| fs | copy | | yes | !54 |
| fs | watch | WatchHandle, WatchEvent | yes, also in Wine | after !54 |
| io | read, write | | yes | on main |
| luau | create, parse, parseExpr, compile, load, span | 82 types of syntax trees | yes | on main |
| luau | resolveModule | | yes | !77 |
| luau | typeofModule | | yes | !47 |
| net/client | request, websocket | Metadata, Response, WebSocketOptions, WebSocket | yes | !53, a draft |
| net/server | serve | ReceivedRequest, ServerResponse, ServerWebSocket, WebSocketHandlers, Server, Handler, Configuration | yes | !53, a draft |
| process | homedir, cwd, exit, execPath, args, env | | yes | on main |
| process | run, system | StdioKind, ProcessRunOptions, ProcessSystemOptions, ProcessResult | yes, also in Wine | !42 |
| system | os, arch, threadCount, hostName, tmpdir, totalMemory, freeMemory, uptime, cpus | CpuInfo | yes; freeMemory and uptime change all the time, so only their kind and size | !76 |
| task | spawn, defer, resume, deferSelf, wait, delay | | yes | on main |
| time | now, since, duration.*, all methods and operators of Duration and Instant | Duration, Instant | yes | on main |
| vm | create | | yes | on main |

## `@std` and `@batteries`

neoc runs Lute's own files, unchanged. So each function is there as soon as the module of `@lute` that it uses is. `shape.luau` beside this folder prints all modules
with all that is in them; both programs print the same, but for network until !53 is in.

## Everything once more, 2026-12-27, 18:00 UTC

Lute 1.0.0 for Linux against two builds: types, names, compiler settings and system information joined (`local/all-joined`), and files, processes and watching
(`local/watch`), whose branches wait for !42. Network is left out until then.

| What | Calls | Result |
| --- | --- | --- |
| 27 modules of `@std`, `@batteries` and `@lute` that only calculate: each function with up to three of 24 values (`every.luau`, `small.luau`) | about 380,000 | same, but for durations made from numbers with no room in an integer: C++ defines no result, neoc raises "duration is too large" |
| `@lute/crypto` (`cr.luau`) | 3,641 | same, compared by kind and size where the result is random |
| `@lute/fs` and `@std/fs`, with the state of the folder after each call (`fsall.luau`) | 3,881 | same |
| `@lute/process`, `@lute/io` | 612 lines | same, but for the order of what the script and a program it starts write into one pipe |
| `@lute/system`, `tmpdir` with 24 values of the environment | | same. The other variables than `TMPDIR` come with !42 |
| `@lute/task`, `@lute/vm` | 184 cases | the differences of `../concurrency/differences.md`, and none that is new |

Lute 1.0.0 crashes when a file is closed twice, and `@std/fs`'s `walk` fails there in a `for` loop, because its older Luau can't wait in one. Both work in neoc.
Not called by themselves: `@std/test`'s runner and reporters, which Lute's own test files use, and `fs.watch`, which was compared earlier in the day with scripts of its own.
