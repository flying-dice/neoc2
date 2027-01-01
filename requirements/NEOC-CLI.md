# neoc CLI

Runs Luau scripts that use Rust, with as little as possible between the two.

Every addition is small, tested, and shows what it costs. The spec is in [features](features/), where
`@next` marks everything that is not built yet, whether it is planned next or later.

## Now

One Luau VM on one thread, or more if a script asks for them, without mlua. Scripts start at once, and can call Rust in a loop without slowing down.
They call [ordinary Rust functions](features/007-offer-ordinary-rust-functions.feature) at no extra cost, and `u64` and `i64` keep every digit.
Where Luau can make it, scripts run as [native code](features/010-run-scripts-as-native-code.feature), unless you turn that off with `--no-native`.
What the command line promises, such as its statuses, is [its contract](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html).
A program that hosts the VM can [limit a script's time and memory](features/018-keep-a-script-within-limits.feature). `neoc` itself sets no limits.

`neoc init hello` [writes a first script](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#start-a-project) that runs as it is, and never changes a file that is there.
Scripts can be [split into files](features/012-split-a-script-into-files.feature).
`neoc eval` runs code from the command line, and `neoc test` runs files and says which failed, both [without setting anything up](features/039-try-code-and-run-tests.feature).

`neoc` has no library of its own: without packages, a script has Luau and its own files. Rust's standard library is in the packages of
[neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std), and Lute's in those of
[neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute). Neither needs the other, and neither has a release yet.
See the library guides for [Rust's](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#use-the-rust-standard-library),
[Lute's](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#use-lute-modules).

A package with a native module can give scripts [functions of neoc](features/021-use-a-native-module.feature). With them, tasks of a script
[wait together](features/019-do-several-things-at-once.feature) for timers and for `async` Rust functions, and a script runs a module
[in another VM](features/020-run-a-module-in-another-vm.feature) on a thread of its own, and so uses more cores.

The [bindgen](MODULE-BINDGEN.md) makes a native module of any Rust crate: functions that take and give numbers, texts and
[values of Rust](features/016-hold-rust-values.feature), which a script can loop over. Its report says which items it offers, and why it does not offer the others.
Rust's standard library is made in this way too. Its package gives scripts `require("std")`, and loads a native package only when a script uses that part.
An editor [finds the functions](features/033-find-rust-functions-in-my-editor.feature) of a native package with [this setup](http://pages.beluga-sirius.net/neoc2-docs-9678d1/use-an-editor.html).

[Packages](features/009-install-packages.feature) made by others come into a project with `neoc install example/pears`, or [from anywhere else](features/022-install-packages-from-anywhere.feature), and a script loads one with `require("@pears")`.
An author checks, builds and [publishes one](features/036-publish-a-package.feature) with `neoc package`.
[How to publish one](http://pages.beluga-sirius.net/neoc2-docs-9678d1/publish-a-package.html), also with a [native module](features/021-use-a-native-module.feature) made from Rust functions.
Whoever uses that needs neither Rust nor a compiler.
`neoc` includes the installer, and reserves only the alias `@neoc`. Another host can start the same installer as a program of its own, and [say which aliases it has itself](features/009-install-packages.feature).

A script needs a [permission](features/017-decide-what-a-script-may-reach.feature) for each native module, by its name, as in `--allow pears`. A library can have several, so that
each is allowed by itself, as in `--allow std-process,std-fs`. To load `std` allows none of them. One that only calculates needs a permission too.
At a terminal, neoc asks, and keeps the answer `always` for the project. `neoc --forget main.luau` takes such answers back, also before another project comes to the same place.

A finished script can be [handed over as one file](features/040-hand-over-a-program.feature), with its modules and data: as a bundle for another `neoc`, or as a program that needs none.
Native modules cannot be in either yet. [The guide](http://pages.beluga-sirius.net/neoc2-docs-9678d1/hand-over-a-program.html) says how.

## Next

- [Stop in time](features/008-stop-in-time.feature), when nobody reads the output or memory runs out

## Later

- Modules and Luau types for any Rust crate, your own included, from the same [bindgen](MODULE-BINDGEN.md)
- Threads of Rust's standard library
