# Review rules for neoc

A panic or an abort that input from outside can reach is a defect: from a script, a file, the network or the environment. An `unwrap` that the
code just above makes safe is not, and neither is one in a test.

## Leave the tests to CI

CI runs all tests, lints and memory checks on every merge request. So do not run `cargo test --workspace`, all tests of a crate, Clippy or Valgrind over
everything, nor anything in a loop to see how often it fails, and do not wait with `sleep` for such a run. Read the code, and run a single test
or a few lines of script only to confirm a particular problem that you suspect. Other changes wait until your review ends.

Neoc sets no limit for scripts. So run each one of yours with limits, such as `ulimit -v 3000000; timeout 60 neoc ...`, and leave nothing running.

The job `cost` is optional. That it has not run is no defect. If this change plausibly makes neoc slower, say that it should be started.

## Not a defect

Report these three as low, if at all:

- **A stated limit:** the code at that place, or a document of this merge request, says what does not work and why. Check the statement: if it is
  untrue, or something wrong is offered or done because of the limit, it is a defect.
- **Impossible input to a build tool:** a file or an argument that no tool and no developer would write, such as rustdoc's JSON after a change by
  hand. It comes from the developer, whose code the build runs anyway.
- **A gap in a test** that hides nothing wrong today. It is a defect if you can name what this merge request does wrong and the test lets through.

None of the three applies to what a script can do, to `unsafe` code, or to the memory of a running program. A defect there counts in full, even if a
comment, a document or a `TODO: clean-code` marker explains it.

## Generated files

Do not read these, they are too large. Leave them out of `git diff`:

```sh
git diff BASE HEAD -- ':!crates/rust-std/generated' ':!crates/module-bindgen/tests/sample/expected-std.md'
```

Tests make them again and compare them:

- `crates/rust-std/generated/`, in `cargo test --package module-bindgen --test committed`
- `crates/module-bindgen/tests/sample/expected-std.md`, in `cargo test --package module-bindgen --test reports`

Add only files here that a test compares, as nobody else notices a change by hand.
