//! Tells errors of scripts on stderr. Whoever reads that can be waiting for something else first, such as the end of a file that a script has open. In Lute, both then wait
//! for each other for ever if the error does not fit into the pipe. So a thread of its own writes them here, and a script goes on after a moment.

use std::{
    collections::VecDeque,
    io::{self, Write},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

/// Usually an error is written at once. Waiting for that keeps the order of what scripts print and of their errors.
const PATIENCE: Duration = Duration::from_millis(100);

struct Errors {
    waiting: VecDeque<String>,
    has_writer: bool,
    /// How many there were, and how many of them are written.
    told: u64,
    written: u64,
}

static ERRORS: Mutex<Errors> = Mutex::new(Errors {
    waiting: VecDeque::new(),
    has_writer: false,
    told: 0,
    written: 0,
});
static CHANGED: Condvar = Condvar::new();

/// Returns once it is written, or after [`PATIENCE`].
pub fn tell(error: &str) {
    let mut line = String::new();
    // A script can raise a text that is so long that there is no memory for another copy.
    if line.try_reserve_exact(error.len() + 1).is_err() {
        write(error);
        write("\n");
        return;
    }
    line += error;
    line.push('\n');

    let mut errors = lock();
    if !errors.has_writer {
        if thread::Builder::new().spawn(write_all).is_err() {
            drop(errors);
            write(&line);
            return;
        }
        errors.has_writer = true;
    }
    errors.waiting.push_back(line);
    errors.told += 1;
    let place = errors.told;
    CHANGED.notify_all();
    drop(CHANGED.wait_timeout_while(errors, PATIENCE, |errors| errors.written < place));
}

/// Waits until all that were told before are written, however long that takes. For when nothing is open any more that their reader could wait for.
pub fn finish() {
    let errors = lock();
    let told = errors.told;
    drop(CHANGED.wait_while(errors, |errors| errors.written < told));
}

/// The same, but gives up once none was written for a while. For when other VMs still have files open.
pub fn finish_or_give_up() {
    const LONGEST_FOR_ONE: Duration = Duration::from_secs(2);

    let mut errors = lock();
    let told = errors.told;
    while errors.written < told {
        let written = errors.written;
        let (after, wait) = CHANGED
            .wait_timeout_while(errors, LONGEST_FOR_ONE, |errors| errors.written == written)
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() {
            return;
        }
        errors = after;
    }
}

fn write_all() {
    let mut errors = lock();
    loop {
        if let Some(line) = errors.waiting.pop_front() {
            drop(errors);
            write(&line);
            errors = lock();
            errors.written += 1;
            CHANGED.notify_all();
        } else {
            errors = CHANGED.wait(errors).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Goes on if nobody can read it. `eprint!` would panic.
fn write(text: &str) {
    let _ = io::stderr().write_all(text.as_bytes());
}

fn lock() -> MutexGuard<'static, Errors> {
    ERRORS.lock().unwrap_or_else(PoisonError::into_inner)
}
