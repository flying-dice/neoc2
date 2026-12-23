# 2026-12-23: typed functions

- **A trait over plain functions is enough.** It takes `str::trim` as it is. Bevy's trick lets `&str` in: one `Fn` bound tells the type, a second one
  says that any lifetime of a call will do.
- A result that borrows from an argument needs the lifetime of the call on the trait itself. As `for<'call> Fn(..) -> ..` the compiler refuses it
  (E0582). A function that returns a `&'static str` does not fit: it needs a function around it that returns a `String`.
- **Catching a panic costs nothing** on a call that does not panic: `catch_unwind` is inlined away. 307 instructions, as behind the handle.
- Each function adds about 725 bytes to a release program (200 of one shape, `(&str, f64) -> Result<String, E>`), so 2,895 may add 2 MB. Sharing
  the code by signature needs a function pointer in the closure. Not tried.
- Checking that 11 bytes are UTF-8 costs 99 instructions.
- **Memory that runs out:** a test refuses each piece in turn. Luau raises for most, but goes on without some, so a refusal need not be an error. It
  also counts on it that memory can always be made smaller.
- Luau's part of a string of `n` bytes is refused softly. Rust's part, such as `text.repeat(n)`, ends the process.

**What a review found and this change leaves alone,** all of it older than typed functions
- A script can end the process when memory is short, with an error text that is large: `text_at` copies it in Rust. Belongs to feature 008.
- When `luau_compile` has no memory for its result, the process ends too.
- On a thread that is panicking, a Luau error in `Vm::new` or `register` ends the process instead of being returned. `run` refuses such a thread.
- No test notices when the check that only arguments 1 to 20 are read is taken out.
