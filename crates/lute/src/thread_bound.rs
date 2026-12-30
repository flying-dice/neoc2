//! Keeps the future of an `async fn` on the thread that has made it, for one that uses state of that thread.

use std::marker::PhantomData;

/// A future that holds one across an `await` is not `Send`. So `module-bindgen` leaves its function out of a native module, which would
/// run it on a thread that does not have the state.
pub(crate) struct OnItsThread(PhantomData<*const ()>);

impl OnItsThread {
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

/// So that rustc keeps it to the end of the function, and with it in the future.
impl Drop for OnItsThread {
    fn drop(&mut self) {}
}
