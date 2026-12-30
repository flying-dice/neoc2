# 2026-12-30: one neutral host with only packages

The test `composition` of `neoc-install` installs neutral packages for `tasks-host`, which has nothing of Lute's or Rust's standard library. What we learned:

- **A clean dependency tree does not say what is linked.** The tests of `minimal-host` look at both, with `neoc` as the control that has everything.
- **A `.luaurc` next to an `init.luau` does not count for that file.** Luau starts to look around the folder. So another file of the package has to use the private alias.
- **`export!` always makes both interfaces.** A library that stands for an older one has to write out `neoc_module_v1` itself.
- **A script that ends does not end what still waits.** A coroutine that waits for a call keeps the program running, as `Vm::run` says. Only a closed one lets it end while the call still runs.
- **A library sees the arguments of the process, and not which are the script's:** [#66](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/66).
- **A library that ends the program can write out what `print` has queued, but not what another library has:** [#67](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/work_items/67).
