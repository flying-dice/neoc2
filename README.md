# neoc2

[Help and Support](http://pages.beluga-sirius.net/neoc2-docs-9678d1/) · [Documentation repository](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2-docs)

Runs Luau scripts that call Rust functions, with Luau built in and as little as possible between the two.

- [What it does now, next and later](requirements/NEOC-CLI.md), and the [spec](requirements/features/) that its tests run
- [What the command line promises](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html): streams, statuses and arguments
- [An image for Docker](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neoc-image.html) with only `neoc`
- [What we decided, and why](decisions/), and [what we learned](.journal/)

[Install a release](http://pages.beluga-sirius.net/neoc2-docs-9678d1/install.html) of neoc or neocloud without Rust, or build from source. Building needs [rustup](https://rustup.rs) and a C++17 compiler. Luau is a submodule:

```sh
git clone --recurse-submodules https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2.git
cd neoc2
cargo build --release
```

Write a first script and run it:

```sh
target/release/neoc init hello
target/release/neoc hello/main.luau
```

Or write a first app for [NeoCloud](requirements/NEOCLOUD.md), and open `http://127.0.0.1:8080/apps/hello-app/` while it runs:

```sh
target/release/neocloud init hello-app
target/release/neocloud dev hello-app
```

Neither `init` [changes a file that is there](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#start-a-project).

Where Luau can, neoc compiles a script to native code before it runs. `neoc --no-native main.luau` leaves that out: a large script then starts sooner,
but a busy one takes longer.

`neoc eval 'print(1 + 1)'` runs code without a file, and `neoc test a.luau b.luau` runs files and [says which failed](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#try-code-and-run-tests).

To use a package from GitHub in a project:

```sh
target/release/neoc install example/pears
```

Then a script can load it:

```luau
local pears = require("@pears")
```

- `require("@pears")` loads the package's `init.luau`, if it has one, and `require("@pears/seeds")` its file `seeds.luau`.
- `neoc` takes `require("pears")` for `require("@pears")`. That is only for the whole name, not for `pears/seeds`, and editors and Luau's own tools need the `@`.
- A package can give itself another name. The names are in `.luaurc`, or in `.config.luau` if the project has that.
- In an `init.luau`, `@pears` is not found if the `.luaurc` is next to it: Luau looks for the names of that file in the folder above. Start the project with a `main.luau`.
- [Publish a package](http://pages.beluga-sirius.net/neoc2-docs-9678d1/publish-a-package.html) of your own.
- [Use an editor](http://pages.beluga-sirius.net/neoc2-docs-9678d1/use-an-editor.html) that knows what packages offer.

neoc has no library of its own. Two are packages, each in a repository of its own, and neither needs the other:

- [neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std) has Rust's standard library, for `require("std")`.
- [neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute) has the library of [Lute](https://github.com/luau-lang/lute), for `@lute/fs` and the others.

Follow the package repositories to install the libraries. See [library permissions](http://pages.beluga-sirius.net/neoc2-docs-9678d1/command-line.html#use-the-rust-standard-library).

A script needs your permission for each native module, by the name of its folder, as in `neoc --allow pears main.luau`. For an installed package that is the name of its repository in
lower case, whatever name your scripts use for it. So a script that uses `require("std").fs` needs `--allow std-fs`, and one that loads `@lute/fs` needs `--allow lute-fs`: the native
packages that do the work.
At a terminal, neoc asks for it, and with the answer `always` it does not ask again in that project: the nearest folder
with a `neoc.json`, or else only that script. A project can list what it needs there, as `{ "allow": ["std-fs", "lute-fs"] }`. The list allows nothing by itself:
neoc asks for each native module separately, when a script loads it, and shows where that is from.
`neoc --forget main.luau` takes your answers back. Do that before you put another project in the same folder, because it would have them too.
[What a permission means](requirements/features/017-decide-what-a-script-may-reach.feature), and what it cannot promise.

`cargo test` runs the unit tests, then the spec against release builds, and prints the times the spec limits.
`cargo test --workspace` also tests the bindgen.

To work on neoc, use the [dev container](.devcontainer/), which has all of this in it. Cargo builds into `/home/dev/target` there, not into `target`.

To give scripts functions of your own, use the `luau-vm` library as in [this example](crates/luau-vm/examples/program.rs).

`crates/luau-vm` runs scripts, `crates/neoc-cli` is the `neoc` program on it, and `crates/luau-sys` builds and binds Luau.
Some of `crates/luau-sys` comes from Lute, under [its license](crates/luau-sys/LICENSE-LUTE), and so do the [modules of Lute](crates/neocloud/LICENSE-LUTE) that `crates/neocloud` gives apps.
`crates/neocloud` is [the server that runs apps](requirements/NEOCLOUD.md), also as [an image for Docker](http://pages.beluga-sirius.net/neoc2-docs-9678d1/neocloud-image.html).
`crates/neoc-module` makes a [native module](http://pages.beluga-sirius.net/neoc2-docs-9678d1/publish-a-package.html#write-a-native-module) from Rust functions, for packages.
`crates/neoc-disk` finds the files of scripts on the disk, as `neoc` does, also for other hosts.
`crates/neoc-install` is the installer. `neoc` includes it, and other hosts can start it as the program `neoc-install` next to them. `crates/neoc-packages` says where hosts and installer find packages.
`crates/app-databases` gives each app of [NeoCloud](requirements/NEOCLOUD.md) a PostgreSQL database of its own.
`crates/sqlx-module` is a native module with which scripts [query PostgreSQL](requirements/features/025-query-postgresql.feature).
`crates/module-bindgen` is a build tool that [decides what scripts get of a Rust crate](requirements/MODULE-BINDGEN.md).
`crates/neoc-module` is the Rust side of a native module. With its attribute and `crates/neoc-build`, [cargo alone builds one](requirements/CARGO-NATIVE-MODULES.md). `examples/shop` is such a project.
Rust's standard library is the package [neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std), generated by `module-bindgen`.
