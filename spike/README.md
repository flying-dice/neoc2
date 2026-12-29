# One host, independently installed libraries

Disposable Linux x86-64 experiment. The shipping CLI stays available for comparison.
The spike host shares the CLI loader, installer dispatch and VM. It passes an empty list to `add_require`.
It only implements the script, install and `NEOC_ALLOW` paths needed by this experiment.

## Reproduce in the dev container

```sh
cargo build -p module-bindgen --bins
(cd spike && "$CARGO_TARGET_DIR/debug/module-bindgen" --native std std)
cargo build --release --manifest-path spike/std/Cargo.toml
cargo build --release -p neoc-cli -p neoc-install -p neoc-spike -p spike-lute -p spike-counter
python3 spike/check.py
cargo test -p neoc-spike --doc
cargo test -p neocloud --bin neocloud sandbox::tests
cargo tree -p neoc-spike --edges normal
stat -c '%n %s' "$CARGO_TARGET_DIR"/release/neoc*
```

The fixture serves release tarballs, SHA256SUMS and native assets over loopback.
It uses the real installer with explicit versions, lockfiles and project aliases. No public package is needed.
Each case starts with a fresh project. The host stays the same file.
The combined case also detaches std while keeping Lute installed.

## Release observations

At the original f85db092 revision all five cases passed on Linux x86-64, including the permission denial checks and detaching std.
The SHA-256 of the executable was unchanged across cases. Rebuilds may have a different digest.

| Artifact at f85db092 | Bytes |
| --- | ---: |
| Existing CLI at the start of the experiment | 22,658,408 |
| Spike host | 3,946,032 |
| std sample | 345,040 |
| Lute sample | 7,349,440 |
| counter sample | 341,112 |

The original Lute file was large for one function. Split its Rust dependencies by capability and inspect linked symbols before shipping.
These are release-profile file sizes as produced by Cargo, without the separate installer.

The host depends directly on neoc-disk, luau-vm, neoc-module and neoc-packages. It uses the shared disk resolver from !127, including the open-directory fallback.
The shipping CLI includes lute, lute-library, rust-std and a direct Tokio dependency. Tokio remains transitive through luau-vm.
The spike has no dynamic libz dependency. Symbol inspection still finds task scheduling, request stopping and the VM's worker completion path.
After !142 the loader referenced all nine operations and the Linux release host grew from 3,994,760 to 9,878,040 bytes.
After !145 the host offers only `NativeOffer::TASKS` and measures 4,035,784 bytes on Linux x86-64. The matrix runs `nm -C` on the unstripped release executable
and checks for unwanted type checker and child VM symbols. This complements the dependency check and the
[host selection tests](../crates/minimal-host/tests/linked.rs).
Binary sizes include differences in CLI features and cannot isolate a library's cost.

The installer reserved `std` and `lute` even for the empty host. The host now uses `neoc_packages::installer::run(args, "")` from !126.
Standalone installation keeps the shipping defaults, and Luau always owns `self`.
The project alias `@std` is also used by Lute's support library today. Keep Lute's internal dependencies package-local before expanding either package.

## What crosses the native interface

- The host project supplies the dependencies for !132's native generator. Build the resulting Linux std module separately. Its Rust source, Luau declarations and omission report are local outputs in spike/std. The matrix exercises borrowed string min and max, optional Duration results and both outcomes of checked byte addition. See the [std](../crates/rust-std/generated/native-gaps.md) and [Lute](../crates/lute-library/native-gaps.md) reports for signatures missing across targets.
- `@lute/task` uses !142 to request four scheduling operations. The matrix checks deferred execution and verifies that the alias disappears without Lute.
- `@lute/fs` calls the existing Rust async implementation of `exists`. Native workers share a module-owned Tokio runtime across calls, following !138. The single filesystem lookup stays on the ordinary worker path. For longer operations, !143 lets a worker poll `Waiting::is_over()` between steps when the host drops a call. That signal cannot interrupt an OS call or detect a coroutine being closed on its own. See the [nursery example](../crates/neoc-module/examples/nursery.rs).
- The counter uses !134's native objects. Closing one invalidates it while the second still advances. Callbacks stay in Luau. The compile-fail tests cover four unsupported direct signatures.
- The host uses the VM’s opt-in Files::has_bare_packages from !125. Existing hosts stay unchanged. With !129 the test analyser can use the same aliases via `--bare-packages`, and typeofModule follows the host setting.
- NeoCloud uses Packages::DEPLOYED from !135 to provision its restricted Lute and SQLx providers at VM creation. They remain linked. This step tests selection and isolation, not dynamic provisioning of tenant code.

## Implementation sequence from a fresh main

1. **Separate the host from its providers.** Reuse neoc-disk. Extract prompt and grant handling from Lute-specific input, embedded files and name mappings. Retain the native origin check before loading. Use the shared runtime and checker alias rules from #46, including package boundaries and type stubs. Remove the installer special case for `@rust/std` types when migrating consumers.
2. **Generate native packages.** Use the native generator from !132. Compare generated outputs on every supported target. Package the supported subset through existing versioned releases.
3. **Prove the remaining ABI needs separately.** Reuse the resource lifetime tests from !138. Stopping a script can leave an operation running. Check which callbacks and child VM operations need public host support (#54). Keep v1 loadable. Specify versioned operations only for cases that cannot live in Luau or ordinary workers. Do not expose raw VM pointers or Rust layouts.
4. **Migrate Lute and std independently.** Move compatibility sources, task and VM APIs, I/O, process, crypto and time implementations out of the host. Keep generic execution and lifecycle machinery. Inventory the remaining Luau checker and vendor Lute code in luau-sys and the VM. Preserve granular grants by separating native capabilities where needed. A single unrestricted package grant cannot reproduce today's per-module permissions.
5. **Provision NeoCloud from trusted artifacts.** Pin its restricted providers at deployment. Preserve app-local database routing, request limits and network restrictions. Never load libraries from uploaded apps. Exercise the existing hosted scenarios before removing embedded providers.
6. **Switch delivery.** Publish packages first, migrate scripts and editor examples, then ship a bare CLI with the installer shortcut. Gate releases on the isolation matrix, transitive dependency checks and binary inspection. Keep the previous release available for rollback.
