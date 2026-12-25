//! What a script has open, such as files. It has a number for each, because the bindgen gives it no objects yet.
//!
//! These belong to a thread, because `neoc` gives each VM a thread of its own, which ends with it. So no script gets at
//! what another VM has open, and nothing stays open after one.

use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicUsize, Ordering},
};

use crate::error::Error;

/// For a `thread_local`.
pub struct Handles<T>(BTreeMap<usize, T>);

impl<T> Handles<T> {
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// The number must come from [`new_handle`].
    pub fn keep(&mut self, handle: usize, open: T) {
        self.0.insert(handle, open);
    }

    pub fn get(&self, handle: usize) -> Option<&T> {
        self.0.get(&handle)
    }

    pub fn get_mut(&mut self, handle: usize) -> Option<&mut T> {
        self.0.get_mut(&handle)
    }

    pub fn remove(&mut self, handle: usize) -> Option<T> {
        self.0.remove(&handle)
    }
}

/// No number is used twice, so a script that keeps the one of a closed file never gets another file.
pub fn new_handle() -> Result<usize, Error> {
    static LAST: AtomicUsize = AtomicUsize::new(0);

    let last = LAST.try_update(Ordering::Relaxed, Ordering::Relaxed, |last| {
        last.checked_add(1)
    });
    last.map(|last| last + 1)
        .map_err(|_| Error::HandlesExhausted)
}
