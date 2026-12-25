//! Locks for data that is right at any time, so that a panic on another thread does no harm to it.

use std::{
    sync::{Mutex, MutexGuard, PoisonError, TryLockError},
    thread,
    time::Duration,
};

/// How often what waits looks whether the script must end.
pub const LOOK_AGAIN: Duration = Duration::from_millis(50);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Nothing if `must_end` says yes, also if the lock is free by then.
pub fn lock_unless<T>(mutex: &Mutex<T>, must_end: impl Fn() -> bool) -> Option<MutexGuard<'_, T>> {
    while !must_end() {
        match mutex.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => thread::sleep(LOOK_AGAIN),
        }
    }
    None
}
