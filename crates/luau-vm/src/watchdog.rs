//! One thread for the whole process that sets a pointer when a time has come.
//!
//! So a script with a time limit does not have to look at the clock. The pointer is Luau's `interrupt`:
//! see `interrupt_of` in `limits.rs`.

use std::{
    collections::BTreeMap,
    io,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicPtr, Ordering},
    },
    thread,
    time::Instant,
};

/// The number keeps apart what ends at the same time.
type Key = (Instant, u64);

struct Pending {
    alarms: BTreeMap<Key, Target>,
    next_number: u64,
    has_started: bool,
}

struct Target {
    pointer: *const AtomicPtr<()>,
    value: *mut (),
}

// SAFETY: whoever makes an `Alarm` promises that the pointer is there. The value is only stored.
unsafe impl Send for Target {}

static PENDING: Mutex<Pending> = Mutex::new(Pending {
    alarms: BTreeMap::new(),
    next_number: 0,
    has_started: false,
});
static EARLIER_ALARM: Condvar = Condvar::new();

/// Sets a pointer when a time has come, or a moment later. If it is dropped before that has happened, it
/// never does.
pub(crate) struct Alarm(Key);

impl Alarm {
    /// # Safety
    /// Until the `Alarm` is dropped, `pointer` must be there, and any access to it atomic, because another
    /// thread sets it. The `Alarm` must be dropped, and not forgotten.
    pub unsafe fn new(at: Instant, pointer: &AtomicPtr<()>, value: *mut ()) -> io::Result<Self> {
        let mut pending = lock();
        if !pending.has_started {
            thread::Builder::new()
                .name("luau-vm watchdog".into())
                .spawn(watch)?;
            pending.has_started = true;
        }
        let key = (at, pending.next_number);
        pending.next_number += 1;
        pending.alarms.insert(key, Target { pointer, value });
        if pending.alarms.first_key_value().map(|(first, _)| *first) == Some(key) {
            EARLIER_ALARM.notify_one();
        }
        Ok(Self(key))
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        // Waits for the lock, under which pointers are set.
        lock().alarms.remove(&self.0);
    }
}

fn watch() {
    let mut pending = lock();
    loop {
        let now = Instant::now();
        let Some(first) = pending.alarms.first_entry() else {
            pending = EARLIER_ALARM
                .wait(pending)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        let (at, _) = *first.key();
        if at <= now {
            let target = first.remove();
            // SAFETY: its `Alarm` is not dropped yet, which would need the lock.
            unsafe { &*target.pointer }.store(target.value, Ordering::Relaxed);
            continue;
        }
        (pending, _) = EARLIER_ALARM
            .wait_timeout(pending, at - now)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

/// Nothing panics halfway through a change, so what a panic left is whole.
fn lock() -> MutexGuard<'static, Pending> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner)
}
