//! What is open is a number for scripts, because the bindgen gives them no objects yet.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::error::Error;

/// No number is used twice in the whole program, so a script that keeps the one of a closed file, or gets one from another VM, never gets another file.
static LAST_NUMBER: AtomicUsize = AtomicUsize::new(0);

pub fn next_number() -> Result<usize, Error> {
    let add_one = |last: usize| last.checked_add(1);
    let last = LAST_NUMBER.try_update(Ordering::Relaxed, Ordering::Relaxed, add_one);
    Ok(last.map_err(|_| Error::HandlesExhausted)? + 1)
}
