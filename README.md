# Compare neoc with Lute 1.0.0

Scripts that run in both programs, and what Lute 1.0.0 printed. Most were written for #21, on 25 to 28 December 2026, on Linux x86-64. They are kept to look things
up, and are not made for `main`. What differs, and why, is on the wiki page
[Differences from Lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/wikis/differences-from-lute).

You need the published Lute 1.0.0 and a release build of neoc. Some scripts have paths of the machine they were written on, such as `/tmp/lute1/x/lute`,
`/tmp/cmp` or `/home/user/wt`: change them first. Never let the real Lute's `fs.copy` write to `/dev/null` or another device.

| Folder or file | What it has |
| --- | --- |
| `api` | `shape.luau` prints every module with all that is in it. `api/final` has the output of both: the same, 408 lines. The names of environment variables were left out |
| `final` | Every function with many values. `api-list.md` is a draft of 27 December, so what it calls missing has been merged since |
| `concurrency` | `@lute/task` and `vm.create`, with `compare.py` and [the reasons for each difference](concurrency/differences.md) |
| `order-after-busy` | What comes first after a busy script (!98). `n1.luau` needs a file `g` beside it |
| `net` | What Lute's HTTP and WebSocket clients and servers do, also on the wire. `net/generator` made the expected results in the tests from it |
| `speed` | `measure.py LUTE NEOC PEER [RUNS]` prints the medians. `PEER` is `gcc -O2 -D_GNU_SOURCE -pthread peer.c -o peer` |
| `windows` | Scripts for Wine |
| `names` | How Lute names scripts in errors |
| `cmp.sh`, `cmpn.sh`, `raw.sh` | Run one script in both and show what differs, for the single scripts beside them |
