# Shipping a host with no embedded libraries

How should a Luau host ship no embedded std or Lute bindings while installing both through the same native module interface as third parties?

The Go, Node.js, Bun, Deno, Python and Lute consultation recommended a small host and separately packaged bindings.
Take Node's [public boundary](https://nodejs.org/api/deprecations.html#dep0111-processbinding) and keep internal VM layouts private.
Keep the [Go linker](https://go.dev/doc/go1.23#linker) lesson in mind when considering access to internal symbols.
Follow Deno's [trust boundary](https://docs.deno.com/runtime/fundamentals/security/) for native code. Check permission before loading.
The [Lute filesystem](https://github.com/luau-lang/lute/blob/primary/lute/fs/src/fs.cpp) illustrates the need to manage waits and resource lifetime.
The consultation suggested shipping libraries alongside the host. The owner wants a bare installation, so both require explicit installation.
The [proposal](../decisions/2026-12-29-install-runtime-libraries.md) records how to reproduce the experiment and deliver the split.
