# Install the runtime libraries

Proposed. Revisits [the Lute-first proposal](2026-12-26-be-lutes-runtime-extended-by-rust.md).

Ship one Luau engine for Rust bindgen modules. A fresh installation has neither standard library.
Install the generated Rust library as `std` and Lute compatibility independently as `lute`.
The latter supplies the existing `@lute/*` aliases. Neither needs the other.
A host chooses its trusted packages. NeoCloud must retain its restrictions on network, filesystem and database access.

Keep the VM, scheduling machinery, resolution, permission checks and native loader generic.
Package authors use the same public ABI and distribution process as both libraries.
Preserve [v1](2026-12-25-let-native-modules-only-describe-themselves.md) and establish the smallest additional interface with executable examples before freezing it.
An installed native library runs with the process's authority. Removing script bindings does not remove the Rust runtime or isolate native code.

See the [consultation](../.journal/2026-12-29-modular-runtime.md) and [experiment and migration steps](../spike/README.md).
