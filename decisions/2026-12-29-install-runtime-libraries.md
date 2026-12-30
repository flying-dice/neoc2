# Install Rust std and Lute independently

Proposed. Revisits [the Lute-first proposal](2026-12-26-be-lutes-runtime-extended-by-rust.md).

Ship one Luau engine for Rust bindgen modules. A fresh installation includes neither Rust std nor Lute.
Install the generated Rust library as `std` and Lute compatibility independently as `lute`.
The latter supplies the existing `@lute/*` aliases. Neither needs the other.
A host chooses its trusted packages. NeoCloud must retain its restrictions on network, filesystem and database access.

Keep the VM, scheduling machinery, resolution, permission checks and native loader generic.
Package authors use the same public ABI and distribution process as both libraries.
Preserve [v1](2026-12-25-let-native-modules-only-describe-themselves.md) and establish the smallest additional interface with executable examples before freezing it.
An installed native library runs with the process's authority. Removing script bindings does not remove the Rust runtime or isolate native code.

Keep `neoc install` in the host. Today it dispatches to a separate `neoc-install` executable.
For the switch, include the installer and its dependencies in the CLI as requested by the owner.
This revisits the [separate installer decision](2026-12-25-lock-packages-and-name-them-in-luaurc.md).
Check that a standalone CLI can install a package without a sibling executable. A bare installation makes no library grants.
The script author chooses `require("std")`, existing `@lute/*` imports, both, or neither.

## Delivery order

1. Build the packages against the public interface while the current CLI still works.
   Generate Rust std and its declarations together. Carry the refusals from `CHANGES_IN_STD` into
   [package metadata](2026-12-30-let-a-package-leave-out-generated-functions.md).
   Replace `process.exit` through the [host](2026-12-30-let-packages-share-the-program-with-their-host.md).
   Preserve output order and the exit status. Keep the [per-module permission model](2026-12-25-allow-scripts-modules-by-name.md).
   A Luau entry point loads separately granted native packages on demand, as in
   [the installed facade test](../crates/neoc-install/tests/packages/sundial.luau).
   Loading `std` must never grant all its operations. Convert shared values without losing precision.
   Keep each live handle with the native library that owns it.
2. Package Lute's Luau files with private support aliases. Adapt the eight thread-bound operations.
   Check which of the 15 error signatures the public API needs. Finish socket cleanup (#63),
   cancellation and shutdown tests. Route file URLs through the filesystem grant, keep socket handles
   with their network owner and share script environment updates between process and proxy code.
   Prove that a filesystem grant cannot load networking. Preserve `@lute/*` imports. Document the
   corresponding native package names for grants such as `@lute/fs` and `@rust/std/fs`. Require
   explicit approval for a new package origin. An alias alone must never transfer a grant.
3. Provision NeoCloud with pinned, trusted providers outside app uploads. Keep its database routing,
   filesystem and network limits. Omit script arguments, terminal access and process exit from app VMs.
4. Have VM-owned objects close files before the host waits for other VMs. On explicit exit use the
   [release hook](2026-12-30-release-what-a-vm-holds-before-exit.md) on the calling VM's thread.
   It must tolerate repeated calls and return without waiting. Keep output hooks separate, as they
   also run before prompts. In the process adapter, call [`share_input()`](2026-12-30-let-packages-give-their-input-away.md)
   before starting a child that inherits stdin. This permanently disables permission prompts for the run.
   Remove the CLI's direct Lute check when unlinking it. Point the checker, editor examples and
   project templates at installed aliases and declarations. Keep Lute's internal `@std` package-local.
   Reserve public `std` for Rust. Document the migration of legacy `@std/json` and `@std/fs` imports
   and test that neither silently binds to the wrong implementation.
5. In the release candidate remove embedded registrations, reserved library names and linked providers
   together. Retain origin checks, grant prompts and the installer. Verify the dependency tree and linked
   symbols on the shipping binary. Stage checksummed assets on all six targets. Test fresh and locked installs, upgrades and removal
   with the actual packages. Repeat the [composition tests](../crates/neoc-install/tests/composition.rs)
   and the existing Lute and NeoCloud suites. Publish compatible packages before the bare CLI.
   Document explicit installation for existing projects and retain the previous release for rollback.

## Acceptance for the switch

Use one byte-identical host executable throughout. In an empty project plain Luau runs and neither
`require("std")` nor `require("@lute/fs")` resolves. Install each library alone, both in either order,
and an unrelated package alone. Check that only installed names resolve, native loads require permission
and removing one library leaves the other usable. Verify these cases in the checker as well.

## Evidence

The [consultation](../.journal/2026-12-29-modular-runtime.md) records the initial decision.
Keep the unmerged MR's commit history. The original Linux experiment is at `f85db092`. The Linux example at `523fa5ae` exercises generated std,
two Lute imports and an independent package on the shared test host. To reproduce it, run
`git worktree add --detach ../neoc2-proof 523fa5ae` and follow `spike/README.md` in that worktree.
The [std](../crates/rust-std/generated/native-gaps.md) and [Lute](../crates/lute-library/native-gaps.md)
reports measure signatures. Check behavioral differences separately, including a destructor panic during generic
`drop` that the native module does not report to the script.
