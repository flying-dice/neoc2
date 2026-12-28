//! How a script gets the handle of a file. The rest of `@lute/fs` comes from the bindgen, but that gives a script a number whether it still wants it or not.

use luau_vm::{Coded, Module, Offer, Returned, State, Value};
use lute::fs::Opened;

use crate::program::nothing_in;

pub const MODULE: Module = Module {
    functions: || vec![Offer::new_async(c"open", open)],
    ..nothing_in(c"@neoc/fs")
};

/// Gives the handle of [`lute::fs::open`]. The script must call `take` with it before it waits again. Otherwise, as when it has closed the coroutine, the file is closed.
async fn open(path: &[u8], mode: &str) -> Result<Untaken, Coded> {
    let opened = lute::fs::open(path, mode).await;
    let opened =
        opened.map_err(|error| Coded::of_kind(error.to_string(), &error.kind(), "error"))?;
    Ok(Untaken(opened))
}

struct Untaken(Opened);

impl Value for Untaken {
    type During<'call> = Self;

    fn give(Self(opened): Self, state: State<'_>) -> Returned<'_> {
        let handle = opened.handle;
        state.keep_for_turn(opened);
        usize::give(handle, state)
    }
}
