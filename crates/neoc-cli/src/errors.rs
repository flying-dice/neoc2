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
    /// How many parts of errors are written.
    parts: u64,
}

static ERRORS: Mutex<Errors> = Mutex::new(Errors {
    waiting: VecDeque::new(),
    has_writer: false,
    told: 0,
    written: 0,
    parts: 0,
});
static CHANGED: Condvar = Condvar::new();

/// Returns once it is written, or after [`PATIENCE`].
pub fn tell(error: &str) {
    let mut line = String::new();
    // A script can raise a text that is so long that there is no memory for another copy.
    if line.try_reserve_exact(error.len() + 1).is_err() {
        write(error.as_bytes());
        write(b"\n");
        return;
    }
    line += error;
    line.push('\n');

    let mut errors = lock();
    if !errors.has_writer {
        if thread::Builder::new().spawn(write_all).is_err() {
            drop(errors);
            write(line.as_bytes());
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

/// The same, but gives up and returns false once nobody has read anything for a while. For when files are still open.
pub fn finish_or_give_up() -> bool {
    const LONGEST_PAUSE: Duration = Duration::from_secs(2);

    let mut errors = lock();
    let told = errors.told;
    while errors.written < told {
        let parts = errors.parts;
        let (after, wait) = CHANGED
            .wait_timeout_while(errors, LONGEST_PAUSE, |errors| errors.parts == parts)
            .unwrap_or_else(PoisonError::into_inner);
        if wait.timed_out() {
            return false;
        }
        errors = after;
    }
    true
}

fn write_all() {
    let mut errors = lock();
    loop {
        if let Some(line) = errors.waiting.pop_front() {
            // So small that a slow reader shows that it still reads.
            for part in line.as_bytes().chunks(4096) {
                drop(errors);
                write(part);
                errors = lock();
                errors.parts += 1;
                CHANGED.notify_all();
            }
            errors.written += 1;
        } else {
            errors = CHANGED.wait(errors).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Goes on if nobody can read it. `eprint!` would panic.
fn write(text: &[u8]) {
    let _ = io::stderr().write_all(text);
}

fn lock() -> MutexGuard<'static, Errors> {
    ERRORS.lock().unwrap_or_else(PoisonError::into_inner)
}
