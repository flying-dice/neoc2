# 2026-12-29: how others carry overloads, pairs and 64-bit integers to native modules, and functions of only some systems

**Asked:** the six consultants: overloads and optional small numbers go through plain data with v1 unchanged, pairs and optional 64-bit integers stay
out until there are new kinds, one source and one file of types serve all systems, and a committed table says what is missing.

**Take**
- Bun, Lute: choose a signature by the kinds of the values, and then stay with it. A number that does not fit is the error of that signature. The bindings in the program do the same.
- All but Lute: do not round 64-bit integers. Deno changed its FFI [in a breaking way](https://github.com/denoland/deno/pull/23981) to be rid of a mix of numbers and big integers.
- All six: `nil` for a function that another system has is a poor error. Go froze `syscall`, [one package with another API on each system](https://go.googlesource.com/proposal/+/refs/heads/master/design/freeze-syscall.md). So the name is there on every system, and a call says where the function is.
- Go, Python: the table that a test makes again. Go has it as [`cmd/api`](https://github.com/golang/go/blob/master/api/README), Python as [`stable_abi.toml`](https://github.com/python/cpython/blob/main/Misc/stable_abi.toml).

**Leave**
- Lute: a generated `init.luau` that makes two results of a list. An error then has the line of that file and not of the script, and a 64-bit integer cannot be in the list.
- Node.js: optional types for what only some systems have. Every call would need a check, also in a script for one system.
- Python: a third entry point before any new kind. Whether v1 gets new kinds is open in issue #53. With one, an older `neoc` refuses the whole library, as Node.js and Bun warn too.
