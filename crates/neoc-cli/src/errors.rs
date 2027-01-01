//! Tells errors of scripts on stderr. Whoever reads that can be waiting for something else first, such as the end of a file that a script has open. Both would then wait
//! for each other for ever if the error does not fit into the pipe. So a thread of its own writes them here, and a script goes on after a moment.

use std::{
    collections::VecDeque,
    io::{self, Write},
    mem,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Usually an error is written at once. Waiting for that keeps the order of what scripts print and of their errors.
const PATIENCE: Duration = Duration::from_millis(100);

struct Errors {
    waiting: VecDeque<String>,
    /// How many there was no memory for, since the last that was written.
    lost: u64,
    has_writer: bool,
    /// How many there were, and how many of them are written.
    told: u64,
    written: u64,
    /// How many parts of errors are written.
    parts: u64,
}

static ERRORS: Mutex<Errors> = Mutex::new(Errors {
    waiting: VecDeque::new(),
    lost: 0,
    has_writer: false,
    told: 0,
    written: 0,
    parts: 0,
});
static CHANGED: Condvar = Condvar::new();
/// Apart from [`ERRORS`], because one that there is no memory for counts too.
static WERE_TOLD: AtomicBool = AtomicBool::new(false);

/// Returns once it is written, or after [`PATIENCE`]. This takes the error itself, because it can be so long that there is no memory for a copy.
pub fn tell(error: String) {
    /// Enough to write.
    const STACK_SIZE: usize = 128 << 10;

    WERE_TOLD.store(true, Ordering::Relaxed);
    let mut errors = lock();
    if errors.waiting.try_reserve(1).is_err() {
        errors.lost += 1;
        return;
    }
    errors.waiting.push_back(error);
    errors.told += 1;
    if !errors.has_writer {
        let writer = thread::Builder::new().stack_size(STACK_SIZE);
        if writer.spawn(write_for_ever).is_err() {
            // Another try comes with the next error. What still waits at the end is written then.
            return;
        }
        errors.has_writer = true;
    }
    let place = errors.told;
    CHANGED.notify_all();
    drop(CHANGED.wait_timeout_while(errors, PATIENCE, |errors| errors.written < place));
}

/// Whether there were any since this was last asked, also in a task or in another VM, which the status of a script leaves out.
pub fn were_told() -> bool {
    WERE_TOLD.swap(false, Ordering::Relaxed)
}

/// Waits until all that were told before are written, however long that takes. For when nothing is open any more that their reader could wait for.
pub fn finish() {
    let errors = lock();
    if !errors.has_writer {
        drop(write_waiting(errors));
        return;
    }
    let told = errors.told;
    drop(CHANGED.wait_while(errors, |errors| errors.written < told));
}

/// The same, but gives up and returns false once nobody has read anything for a while. For when files are still open.
pub fn finish_or_give_up() -> bool {
    const LONGEST_PAUSE: Duration = Duration::from_secs(2);

    let mut errors = lock();
    if !errors.has_writer {
        // Without a thread, this can only wait until somebody reads.
        drop(write_waiting(errors));
        return true;
    }
    let told = errors.told;
    let mut progress = (errors.parts, unread());
    let mut since = Instant::now();
    while errors.written < told {
        (errors, _) = CHANGED
            .wait_timeout(errors, PATIENCE)
            .unwrap_or_else(PoisonError::into_inner);
        let now = (errors.parts, unread());
        if now != progress {
            progress = now;
            since = Instant::now();
        } else if since.elapsed() >= LONGEST_PAUSE {
            return false;
        }
    }
    true
}

/// How many bytes are in the pipe, where the system tells. A reader can take a few of them long before there is room for more.
fn unread() -> Option<u64> {
    #[cfg(unix)]
    return rustix::io::ioctl_fionread(io::stderr()).ok();
    #[cfg(not(unix))]
    None
}

fn write_for_ever() {
    let mut errors = lock();
    loop {
        errors = write_waiting(errors);
        errors = CHANGED.wait(errors).unwrap_or_else(PoisonError::into_inner);
    }
}

fn write_waiting(mut errors: MutexGuard<'static, Errors>) -> MutexGuard<'static, Errors> {
    while let Some(error) = errors.waiting.pop_front() {
        // So small that a slow reader shows that it still reads.
        for part in error.as_bytes().chunks(4096).chain([&b"\n"[..]]) {
            drop(errors);
            write(part);
            errors = lock();
            errors.parts += 1;
            CHANGED.notify_all();
        }
        let lost = mem::take(&mut errors.lost);
        if lost > 0 {
            drop(errors);
            write(format!("errors without memory to tell them: {lost}\n").as_bytes());
            errors = lock();
        }
        errors.written += 1;
        CHANGED.notify_all();
    }
    errors
}

/// Goes on if nobody can read it. `eprint!` would panic.
fn write(text: &[u8]) {
    let _ = io::stderr().write_all(text);
}

fn lock() -> MutexGuard<'static, Errors> {
    ERRORS.lock().unwrap_or_else(PoisonError::into_inner)
}
