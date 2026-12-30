# 2026-12-30: consultants on the memory of native libraries

**Asked:** the six consultants: a library has one number that says how many bytes it holds, and `neoc` reads it to know when to collect. What fails, and what did
their runtimes end up with? What we propose is in [the decision](../decisions/2026-12-30-count-what-native-libraries-hold.md).

**Take**
- Node.js, Bun, and in other words Go, Deno, Python and Lute: an allocator of Rust does not see the `malloc` of C code, or a memory map. So an author can add such bytes to the same number.
- Node.js: set the next threshold only after all that was freed is counted. In [an open bug](https://github.com/nodejs/node/issues/66859), V8 counts it too late, and gigabytes stay.
- Go, Node.js, Deno, Lute: keep the last number of each library once for the process, and swap it atomically, or two VMs add the same change twice.
- Go, Python, Lute: closing by hand stays the first way, and the collector the backup. The guide keeps saying so.
- Deno: a number that says how much there is now is better than reports of changes. V8 replaces its call for those with
  [one that checks that they add up to zero](https://github.com/v8/v8/blob/main/include/v8-external-memory-accounter.h).

**Leave**
- A function for each object that says its size, as in JavaScriptCore. It tells garbage from caches, but Bun [counted shared bytes repeatedly](https://github.com/oven-sh/bun/pull/41554), and a generated library cannot know the size.
- Nothing at all, as in Go and Lute: a crate would behave differently when it is installed.
- The memory of the process as the system sees it: Python [tried that and took it back](https://github.com/python/cpython/pull/149475).
