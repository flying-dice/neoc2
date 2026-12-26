//! One thread for the whole process that ends runs when their time has come, so that a script does not have to look at the clock.

use std::{
    collections::BTreeMap,
    io,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Instant,
};

use crate::run_end::{Reason, RunEnd};

/// The number keeps apart what ends at the same time.
type Key = (Instant, u64);

struct Pending {
    alarms: BTreeMap<Key, RunEnd>,
    next_number: u64,
    has_started: bool,
}

static PENDING: Mutex<Pending> = Mutex::new(Pending {
    alarms: BTreeMap::new(),
    next_number: 0,
    has_started: false,
});
static EARLIER_ALARM: Condvar = Condvar::new();

/// Ends a run when a time has come, or a moment later, unless it is dropped before.
pub(crate) struct Alarm(Key);

impl Alarm {
    pub fn new(at: Instant, end: RunEnd) -> io::Result<Self> {
        let mut pending = lock();
        if !pending.has_started {
            thread::Builder::new()
                .name("luau-vm watchdog".into())
                .spawn(watch)?;
            pending.has_started = true;
        }
        let key = (at, pending.next_number);
        pending.next_number += 1;
        pending.alarms.insert(key, end);
        if pending.alarms.first_key_value().map(|(first, _)| *first) == Some(key) {
            EARLIER_ALARM.notify_one();
        }
        Ok(Self(key))
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        lock().alarms.remove(&self.0);
    }
}

#[expect(clippy::disallowed_methods, reason = "no script waits for this thread")]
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
            let end = first.remove();
            drop(pending);
            end.end_for(Reason::Limit);
            pending = lock();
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
