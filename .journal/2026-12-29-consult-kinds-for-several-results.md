# 2026-12-29: how others carry optional integers, several results and the wrong type of argument

**Asked:** the six consultants: a kind for each optional 64-bit integer, with a word that says whether it is there, one kind for several results as a
list of tagged values, and no conversion between numbers and texts where the caller of a Rust function chooses the type.

**Take**
- All six: the word beside the integer, not a pointer and not a special value. Python's [`-1`](https://docs.python.org/3/c-api/long.html) for an error is also a valid integer. Go, Node.js, Bun, Deno: the word is 0 or 1, and
  anything else is an error.
- Go, Deno: a result says beforehand how many values it has and which. Go puts them in the signature. A list of tagged values lets a library change them with each call, and a mistake shows only then. So the declared kind has the
  kinds of all items in it, one in each byte.
- Node.js, Bun, Python, Lute: do not fix for good what an item can be. With the kinds in the declaration, a new one is refused on loading as everywhere else.
- Lute: a pair that is missing is one `nil`, as in Luau's own [`string.find`](https://github.com/luau-lang/luau/blob/0.751/VM/src/lstrlib.cpp#L718).
- All six: no number for a text where the type is chosen. Node.js had to [tighten](https://nodejs.org/api/deprecations.html#dep0162-fswrite-fswritefilesync-coercion-to-string) this later, which broke callers.

**Leave**
- Node.js: one object with named fields for several results. Rust does not name them, and the bindings give several values.
- Python: `max(10, 9)` that compares numbers. The bindings do not offer it either, so it is another change.
- Python, Lute: objects among several results now. `v2` has one place for the type of an object, so they need more thought. The declaration has room for them.
