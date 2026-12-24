# 2026-12-24: a panel about the design of the bindgen

**Asked:** five experts and a neutral one: which design says for any crate what scripts get of it, with the least code and the fewest corrections?
Ours read rustdoc's JSON with rules of its own. Reviews had left 138 required remarks, and each round found crates for which a rule was wrong.

**Take**
- rustc's own libraries, as in Clippy and Miri. [Crubit](https://github.com/google/crubit/blob/main/docs/overview/build_systems.md) does it for
  C++ bindings, also on stable Rust. The trial offered the same 815 functions of std with 797 lines instead of 2,848.
- One pinned Rust. [Miri](https://github.com/rust-lang/miri/blob/master/CONTRIBUTING.md) pins a commit of rustc,
  [Clippy](https://github.com/rust-lang/rust-clippy/blob/master/rust-toolchain.toml) a nightly. Kani pins a beta, and [plans
  stable](https://github.com/model-checking/kani/pull/5347) for February 2027.
- `luau-vm`'s traits as the question, so that the bindgen has no list of types.
- A smaller promise: one reason for each item, and no other paths or counts.

**Leave**
- rustdoc's JSON, which [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks) reads: it leaves `pub use` and traits to us.
- A list of paths to bind, as in [Yaegi](https://github.com/traefik/yaegi): what is new in std would wait until somebody adds it.
- rustc's help texts as the source of paths: they are for people.

**Decided:** [ask rustc](../decisions/2026-12-24-ask-rustc-what-a-crate-offers.md).
