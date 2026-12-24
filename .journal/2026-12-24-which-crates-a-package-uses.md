# 2026-12-24: which crates a package uses

**Asked:** experts for cargo, Clippy and Miri, separate rustc drivers, tools used as a library, and a skeptic: how should the bindgen learn it?
All five chose cargo's build plan, each without seeing the others.

**Take**
- `--unit-graph` for one call, as
  [workers-rs](https://github.com/cloudflare/workers-rs/blob/main/worker-build/src/build/target.rs) does.
  Charon [selects crates with it](https://github.com/AeneasVerif/charon/pull/1565).
- `cargo rustc --print=sysroot`, for the rustc in cargo's settings.

**Leave**
- `RUSTC_WORKSPACE_WRAPPER`: cargo never calls it if the build script does not compile. Dylint's test library
  [refused it too](https://github.com/trailofbits/dylint/blob/1ca24c5/utils/testing/src/lib.rs#L272), since it needs a program of its own.
- `--build-plan`, which cargo [has removed](https://github.com/rust-lang/cargo/pull/16212).

**Watch**
- With `RUSTC_BOOTSTRAP=1`, as workers-rs has it, rustc tells cargo more `cfg`s than in the build. rust-analyzer only makes cargo a nightly one.
- With `feature-unification = "workspace"` in its settings, only the plan names what other packages turn on.
