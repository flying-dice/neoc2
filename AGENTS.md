# NeoC2 technical reference

The `neoc` binary runs Luau scripts that call Rust functions. Luau is a Git submodule.
It has no library of its own. Rust's standard library (`require("std")`) and Lute's (`@lute/*`) are packages, in the separate repositories
[neoc-std](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-std) and [neoc-lute](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc-lute).
`neocloud` has the modules of Lute that it gives apps in `crates/neocloud/luau`.
The build requires Rust and a C++17 compiler. Native code generation is enabled where supported.
`neoc --no-native main.luau` runs without native compilation.

[CLI contract](docs/command-line.md) · [Requirements](requirements/NEOC-CLI.md) · [Executable specifications](requirements/features/) · [Design decisions](decisions/)

## Product documentation

NeoC2 is pre-release. Describe only what the product does. Write headings, descriptions, briefs, examples, captions and navigation around the task and its observable result. Never frame guidance as a migration, compare product generations, describe removed behaviour or promise roadmap features. State supported platforms, prerequisites and limits directly. Preserve literal API values and error messages. Explain app version history and rollback only as operations the reader can perform.

Check this rule during authoring and independent Luna review. See [the Help workflow](.journal/2027-01-01-help-workflow.md).

## Build environment

The [dev container](.devcontainer/README.md) stores Cargo artifacts in `/home/dev/target`.
A full build can occupy more than 6 GB.

| Operation | Command |
| --- | --- |
| Initialize submodules | `git submodule update --init` |
| Start the container | `devcontainer up --workspace-folder .` |
| Execute a command in the container | `devcontainer exec --workspace-folder . COMMAND` |
| Release build | `cargo build --release` |
| Run a script | `cargo run --release -p neoc-cli --bin neoc -- main.luau` |
| Formatting | `cargo fmt` |
| Lint a crate | `cargo clippy -p CRATE --all-targets -- -D warnings` |

## Test targets

| Target | Command |
| --- | --- |
| Workspace member | `cargo test -p CRATE` |
| Luau VM unit tests filtered by module | `cargo test -p luau-vm --lib MODULE` |
| CLI binary | `cargo test -p neoc-cli --bin neoc` |
| CLI integration test | `cargo test -p neoc-cli --test NAME` |
| Binding generator reports | `cargo test -p module-bindgen --test reports` |
| Generated bindings | `cargo test -p module-bindgen --test committed` |
| Installation of a generated native package | `cargo test -p neoc-install --test generated_package` |
| `neoc package`, from a build to an installation | `cargo test -p neoc-install --test published_package --test publish_on_github` |
| Release on GitHub by `neoc package publish`, offline | `cargo test -p neoc-install --lib on_github` |
| One neutral host with each set of packages | `cargo test -p neoc-install --test composition` |
| Scenario name filter | `cargo test -p CRATE --test features -- --name 'PART OF THE NAME'` |

The `features` target exists in `app-databases`, `module-bindgen`, `neoc-cli`, `neoc-install`, `neocloud` and `sqlx-module`.
`crates/orchard-native` stands for any generated package in these tests. The tests of Rust's standard library are in neoc-std.
CLI scenarios exercise release binaries because the specifications include time limits.
The [NeoCloud API examples](docs/neocloud-api.md) are executable scenarios named “examples of the contract”.
The [Valgrind configuration](.gitlab-ci.yml) covers the `luau-vm` library and its `collecting` integration test.

## Performance

`bash bench/check.sh` measures instruction counts in the x86-64 dev container. Shared-host load makes elapsed times unreliable.
The [benchmark scripts](benchmarks/README.md) isolate the named operation from input construction and formatting.

## Closing an issue

Keep the two documentation tasks from the [issue template](.gitlab/issue_templates/Default.md) on every ticket, including tickets created through the API.
Before closure, link a dedicated GitLab wiki guide with a working example and expected result. Commit the [Spotlight](spotlight/README.md) script under `spotlight/`. Store the WebM under `spotlight/` in the separate wiki repository, embed it in the guide and link it from the ticket.
Check the guide and play the upload before ticking both boxes. Use `Refs: #N` until the evidence is in place so merging cannot close the issue early.
