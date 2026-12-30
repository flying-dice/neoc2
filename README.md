# neoc2

Runs Luau scripts that call Rust functions, with Luau built in and as little as possible between the two.

- [What it does now, next and later](requirements/NEOC-CLI.md), and the [spec](requirements/features/) that its tests run
- [What the command line promises](docs/command-line.md): streams, statuses and arguments
- [What we decided, and why](decisions/), and [what we learned](.journal/)

Needs [rustup](https://rustup.rs) and a C++17 compiler. Luau is a submodule:

```sh
git clone --recurse-submodules https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2.git
cargo build --release
target/release/neoc main.luau
```

Where Luau can, neoc compiles a script to native code before it runs. `neoc --no-native main.luau` leaves that out: a large script then starts sooner,
but a busy one takes longer.

To use a package from GitHub in a project:

```sh
target/release/neoc install example/pears
```

Then a script can load it:

```luau
local pears = require("@pears")
```

- `require("@pears")` loads the package's `init.luau`, if it has one, and `require("@pears/seeds")` its file `seeds.luau`.
- A package can give itself another name. The names are in `.luaurc`, or in `.config.luau` if the project has that.
- In an `init.luau`, `@pears` is not found if the `.luaurc` is next to it: Luau looks for the names of that file in the folder above. Start the project with a `main.luau`.
- [Publish a package](docs/publish-a-package.md) of your own.
- [Use an editor](docs/use-an-editor.md) that knows what `@rust/std` and packages offer.

Rust's standard library is built in, as `@rust/std`. The library of [Lute](https://github.com/luau-lang/lute) is not: `@lute/fs` and the others come from packages in a repository of their own,
[neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute). They have no release yet, so build and install them locally, as that repository says.

A script needs your permission for each module of `@rust/std` that reaches something outside of the script, such as files, as in
`neoc --allow @rust/std/fs main.luau`, and for each native module, by the name of its folder, as in `--allow pears`. For an installed package that is the name of its repository in
lower case, whatever name your scripts use for it. So a script that loads `@lute/fs` needs `--allow lute-fs`, the native package that does the work.
At a terminal, neoc asks for it, and with the answer `always` it does not ask again in that project: the nearest folder
with a `neoc.json`, or else only that script. A project can list what it needs there, as `{ "allow": ["@rust/std/fs", "lute-fs"] }`, and neoc asks for all its modules of
`@rust/std` at once. For each native module it asks separately, when a script loads it, and shows where that is from.
`neoc --forget main.luau` takes your answers back. Do that before you put another project in the same folder, because it would have them too.
[What a permission means](requirements/features/017-decide-what-a-script-may-reach.feature), and what it cannot promise.

`cargo test` runs the unit tests, then the spec against release builds, and prints the times the spec limits.
`cargo test --workspace` also tests the bindgen.

To work on neoc, use the [dev container](.devcontainer/), which has all of this in it. Cargo builds into `/home/dev/target` there, not into `target`.

To give scripts functions of your own, use the `luau-vm` library as in [this example](crates/luau-vm/examples/program.rs).

`crates/luau-vm` runs scripts, `crates/rust-std` is Rust's standard library for it, `crates/neoc-cli` is the `neoc` program on both, and `crates/luau-sys` builds and binds Luau.
Some of `crates/luau-sys` comes from Lute, under [its license](crates/luau-sys/LICENSE-LUTE), and so do the [modules of Lute](crates/neocloud/LICENSE-LUTE) that `crates/neocloud` gives apps.
`crates/neocloud` is [the server that runs apps](requirements/NEOCLOUD.md).
`crates/neoc-module` makes a [native module](docs/publish-a-package.md#write-a-native-module) from Rust functions, for packages.
`crates/neoc-disk` finds the files of scripts on the disk, as `neoc` does, also for other hosts.
`crates/neoc-install` is the program behind `neoc install`, and `crates/neoc-packages` says where both programs find packages.
`crates/app-databases` gives each app of [NeoCloud](requirements/NEOCLOUD.md) a PostgreSQL database of its own.
`crates/sqlx-module` is a native module with which scripts [query PostgreSQL](requirements/features/025-query-postgresql.feature).
`crates/module-bindgen` is a build tool that [decides what scripts get of a Rust crate](requirements/MODULE-BINDGEN.md).
