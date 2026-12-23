# neoc against other runtimes

One short program per language for `start`, `calls`, `numbers`, `text`, `map`, `sort`, `objects`. On Debian 12 x86-64:

```sh
bash bench/runtimes/setup.sh               # every runtime of pins.txt, and a release neoc
python3 bench/runtimes/run.py sort map     # adds 10 rounds per name to results/<today>/raw.jsonl and rewrites tables.md
```

Compared: neoc, upstream `luau`, Lute, Lua 5.4, LuaJIT, CPython, Node.js, Bun, Deno, Ruby, Go, and Rust as the floor.
"Whole" is one run including start-up. "Warm" is the operation alone: 11 repeats in one process, median of the later 6.
`raw.jsonl` holds every single run and is too large to review, so it stays on the machine that made it.
Not compared: JSON, files, HTTP and native calls. neoc has no answer to them yet, or each language needs an extension.

## The guard, on every merge request

```sh
git submodule update --init --depth 1
bash bench/runtimes/setup.sh --guard       # only Lute and Go, checked against their SHA-256 in pins.txt
cargo build --release -p neoc-cli
python3 bench/runtimes/guard.py            # exit 1: neoc became slower than guard.json allows
```

`guard.json` holds neoc's time over Lute's and over Go's (`start`: whole run; the others: warm). An operation fails only if
**both** are over its limit, with the whole 95% interval; one alone is a warning. So the guard passes a slowdown just past the
limit, or one that a busy machine hides from either one, now or when the baseline was measured.
The limit is twice the worst noise of the baseline's passes, at least 5%: neoc against itself, or a pass against the median
pass. Over 10% the operation is neither guarded nor measured by the check.

To renew `guard.json`, after changing Lute or Go or if unchanged code warns or fails in CI: start the manual job
`runtimes-baseline` on a merge request, and commit its artifact `guard.json`, unless a bad run cost an operation its limit.
