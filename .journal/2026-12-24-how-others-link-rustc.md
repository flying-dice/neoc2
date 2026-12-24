# 2026-12-24: how others link rustc

**Asked:** an expert each for Clippy, Miri, rustdoc, Kani, Charon, Dylint, Crubit and bevy_mod_scripting: what held, and what broke?

**Take**
- A front end without rustc, and a driver beside it, as in [Clippy](https://github.com/rust-lang/rust-clippy/blob/a1af8474/src/main.rs). A driver
  that is started alone gives [a bare error of the loader](https://github.com/rust-lang/rust-clippy/issues/15509).
- rustc's libraries before all others: Kani once [loaded the wrong ones](https://github.com/model-checking/kani/issues/1709).
- Paths from cargo's messages, as [ui_test](https://github.com/oli-obk/ui_test/blob/719fb41b8189d5736964e501ea98dd1b3e924860/src/dependencies.rs)
  does for Miri. Cargo's folders [changed](https://github.com/rust-lang/rust-clippy/pull/16966).

**Leave**
- `RUSTC_WORKSPACE_WRAPPER`, to run inside cargo's build: it [broke Charon with sccache](https://github.com/AeneasVerif/charon/issues/591).
- `rustc_public`, rustc's interface for tools: it lacks `pub use`, `doc(hidden)` and questions about traits.

**For the next step**
- Bindings made on one system must compile on all: some [did not on Arm](https://github.com/makspll/bevy_mod_scripting/issues/70). CI compares them.
- Count their size and build time from the start. bevy_mod_scripting had 4.3 MB; [without them, 209 s became
  51](https://github.com/makspll/bevy_mod_scripting/blob/main/docs/src/ReleaseNotes/0.24.0.md).
- A text of the documentation keeps the item where it was written: [its links start there](https://github.com/rust-lang/rust/issues/65983).
