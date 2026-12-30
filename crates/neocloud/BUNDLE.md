# Lute's `@std` in NeoCloud

By default, `neocloud` is built without Lute's `@std`. A build can take the modules that apps get from a copy of Lute's source.

| `NEOCLOUD_LUAU_BUNDLE` | Build | `cfg(neocloud_bundle)` |
| --- | --- | --- |
| Not set | Standalone. Needs no other repository. | Not set |
| Absolute path of the folder `lute/std/libs` of Lute | With 17 modules of `@std`, unchanged | Set |
| Anything else, also an empty value | Fails, and names each file that is missing, empty or not UTF-8 | |

In the container, with the `neoc-lute` repository at `/lute`:

```sh
NEOCLOUD_LUAU_BUNDLE=/lute/vendor/lute/lute/std/libs cargo build --release -p neocloud
```

`build.rs` has the list of the files, and reads no others. Their content becomes part of the program, which does not read the folder when
it runs. Cargo builds again if the variable or one of the files changes.

The folder must be one that you trust: the build checks that the files are there, not that they are those of a certain version of Lute.

## Source

The files are those of Lute 1.0.0. `neoc-lute` has them in `vendor/lute`, as files and not as a submodule, so it does not record their commit.
This repository has Lute as the submodule `vendor/lute` at its commit `02c17f8feb05443f6534fe03dccfbd8503bf716f`. This prints the commit of
Lute there:

```sh
git ls-tree 02c17f8feb05443f6534fe03dccfbd8503bf716f vendor/lute
```

On 2026-12-30, `lute/std/libs` was the same in that submodule and in `neoc-lute`, compared with `diff -r`. To compare them again, with a
checkout of that commit and its submodules in `NEOC2`:

```sh
diff -r "$NEOC2/vendor/lute/lute/std/libs" /lute/vendor/lute/lute/std/libs
```

The folder has 35 modules and a `.luaurc`. A build takes these 17, and nothing else:

| Folder | Files |
| --- | --- |
| `.` | `json.luau`, `net.luau`, `stringext.luau`, `tableext.luau`, `task.luau` |
| `path` | `pathinterface.luau`, `types.luau`, `posix/types.luau`, `win32/types.luau` |
| `test` | `assert.luau`, `env.luau`, `failure.luau`, `init.luau`, `reporter.luau`, `types.luau` |
| `time` | `duration.luau`, `init.luau` |

The other 18 need a module of `@lute` that apps do not get. `NEED_REFUSED` in `src/library.rs` has their names.

## What an app gets

| Module | Standalone | With the bundle |
| --- | --- | --- |
| `@lute/*` | The same | The same |
| `@std` modules that need a refused module, such as `@std/fs` | An error that names the refused module | The same error |
| Other `@std` modules, such as `@std/json` | An error, because there is no such module | The module |

The alias `@std` belongs to NeoCloud in both builds. `NEED_REFUSED` puts files there in a standalone build too, so an alias `std` in the `.luaurc` of an app has no
effect, and `@std/json` stays an error also if the app has a `json.luau` there. This is on purpose: `@std/fs` always names the refused module, and no name means the app's
own file in one build and Lute's in the other. An app that brings its own copy of `@std` gives it another alias, such as `@mystd`.
[The spec](../../requirements/features/024-open-an-app-at-a-url.feature) lists all aliases that belong to NeoCloud.

NeoCloud's own files for `@lute` and `@internal` are in `luau/`, and are in every build. `src/library.rs` lists them and the refused modules.

## Checks

Standalone:

```sh
env -u NEOCLOUD_LUAU_BUNDLE cargo clippy -p neocloud --all-targets -- -D warnings
env -u NEOCLOUD_LUAU_BUNDLE cargo test -p neocloud
```

With the bundle:

```sh
export NEOCLOUD_LUAU_BUNDLE=/lute/vendor/lute/lute/std/libs
cargo clippy -p neocloud --all-targets -- -D warnings
cargo test -p neocloud
```

Each of these must fail, with a message that names the variable:

```sh
NEOCLOUD_LUAU_BUNDLE= cargo check -p neocloud
NEOCLOUD_LUAU_BUNDLE=vendor/lute/lute/std/libs cargo check -p neocloud
NEOCLOUD_LUAU_BUNDLE=/lute/vendor/lute cargo check -p neocloud
```

Tests that load one of the 17 modules need `#[cfg(neocloud_bundle)]`, or `cfg!(neocloud_bundle)` to select what they expect. The build script
sets it for all targets of this crate, and for no other crate.
