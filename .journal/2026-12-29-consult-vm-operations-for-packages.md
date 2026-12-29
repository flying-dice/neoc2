# 2026-12-29: consultants on operations of the VM for installed packages

**Asked:** the six consultants: a native library names functions of `neoc` in its description, and `neoc` puts its own there for the package's Luau files (A). A function on
another thread can ask whether anybody still waits for it (B). What fails, and what can never change later?
What we propose is in [the decision](../decisions/2026-12-29-let-native-modules-name-functions-of-neoc.md).

**Take**
- All six: what a name means is fixed for ever, with its errors, and a change gets a new name. Lute had to split [`deferSelf`](https://github.com/luau-lang/lute/pull/874) off `defer`.
- Python, Node.js: the function goes into the table of each VM, never into the library, which all VMs share.
- Lute: `vm.create` finds a path from [whoever calls it](https://github.com/luau-lang/lute/blob/b1d3dcad298748ccfaa45a6db4728b0e7c8c5585/lute/vm/src/spawn.cpp#L237-L243). So the guide says when that is the package and when the script.
- All six on B: worth adding, for asking only. A callback brings races, and a call that is started frees a thread but cancels nothing.
  It comes as a change of its own.

**Leave**
- Node.js, Bun, Deno: a public module that any script can load, with a permission of its own, because the library only carries the names. But then scripts see
  something of our own, which the owner has ruled out, and it would be a grant beside the one for the package.
- Node.js, Bun, Deno: the names in the question for permission. `neoc` asks before it opens the library, because opening it runs its code. Only then could it read them.
- Python, Deno: names that a module can do without. A flag can say that later. Until then, a package for an older `neoc` leaves the name out.
