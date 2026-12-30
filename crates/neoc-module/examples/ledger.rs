//! A package that writes to stdout from a thread of its own, as one that logs or draws does. `ledger.luau` beside this file has
//! what scripts load, and `ledger-native.luau` the types.
//!
//! What is queued would be lost when the program ends, so the library has a flush hook. For the tests, it can hold its writes back,
//! and its hook can hang.
//!
//! It also starts programs that share its stdin.

use std::{
    collections::VecDeque,
    io::{self, Write},
    process::Command,
    sync::{Condvar, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use neoc_module::{Coded, Module, NeocFunction};

static LEDGER: Mutex<Ledger> = Mutex::new(Ledger {
    waiting: VecDeque::new(),
    queued: 0,
    written: 0,
    failed: 0,
    flushed: 0,
    hurried: 0,
    held_until: None,
    has_writer: false,
    hangs: false,
});
static CHANGED: Condvar = Condvar::new();

struct Ledger {
    waiting: VecDeque<String>,
    /// How many lines there ever were, how many of them the writer is done with, and which was the last that it could not write.
    queued: u64,
    written: u64,
    failed: u64,
    /// Up to this one, the hook has told of them.
    flushed: u64,
    /// Up to this one, the lines are not held back.
    hurried: u64,
    held_until: Option<Instant>,
    has_writer: bool,
    hangs: bool,
}

/// Nothing panics while it has this, so the lock is never poisoned.
fn ledger() -> MutexGuard<'static, Ledger> {
    LEDGER.lock().unwrap()
}

/// Writes at once.
fn say(line: &str) -> Result<(), Coded> {
    write_line(line).map_err(|error| Coded::new(&error, "not_written"))
}

fn write_line(line: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{line}")?;
    stdout.flush()
}

/// Has the writer thread write the line, when it gets to it.
fn queue(line: &str) -> Result<(), Coded> {
    let mut all = ledger();
    if !all.has_writer {
        // Without a thread, the next call tries again.
        let writer = thread::Builder::new().spawn(write_queued);
        writer.map_err(|error| Coded::new(&error, "no_thread"))?;
        all.has_writer = true;
    }
    all.waiting.push_back(line.to_owned());
    all.queued += 1;
    CHANGED.notify_all();
    Ok(())
}

/// The writer writes nothing for so long, unless the hook is called.
fn hold(milliseconds: u32) {
    ledger().held_until = Some(Instant::now() + Duration::from_millis(milliseconds.into()));
    CHANGED.notify_all();
}

/// From now on, the hook never returns, which breaks its promise.
fn hang() {
    ledger().hangs = true;
}

/// Runs `command` in the shell, with the stdin, stdout and stderr of this program, and returns once that has ended.
fn start(command: &str) -> Result<(), Coded> {
    let (shell, flag) = if cfg!(windows) {
        ("cmd", "/c")
    } else {
        ("sh", "-c")
    };
    let status = Command::new(shell).args([flag, command]).status();
    status.map_err(|error| Coded::new(&error, "not_started"))?;
    Ok(())
}

fn write_queued() {
    let mut all = ledger();
    loop {
        let held = all
            .held_until
            .map(|until| until.saturating_duration_since(Instant::now()))
            .filter(|left| !left.is_zero() && all.written >= all.hurried);
        if let Some(left) = held {
            all = CHANGED.wait_timeout(all, left).unwrap().0;
        } else if let Some(line) = all.waiting.pop_front() {
            drop(all);
            let result = write_line(&line);
            all = ledger();
            all.written += 1;
            if result.is_err() {
                all.failed = all.written;
            }
            CHANGED.notify_all();
        } else {
            all = CHANGED.wait(all).unwrap();
        }
    }
}

/// Writes out what is queued now, held back or not. A line that could not be written since the last time is not out either.
fn flush(limit: Duration) -> bool {
    let mut all = ledger();
    if all.hangs {
        drop(all);
        loop {
            thread::park();
        }
    }
    let target = all.queued;
    let done_before = all.flushed;
    all.hurried = all.hurried.max(target);
    CHANGED.notify_all();
    let waited = CHANGED.wait_timeout_while(all, limit, |all| all.written < target);
    let mut all = waited.unwrap().0;
    if all.written < target {
        return false;
    }
    all.flushed = all.flushed.max(target);
    all.failed <= done_before
}

fn module() -> Module {
    let neoc = Module::new()
        .from_neoc(NeocFunction::FlushOutput)
        .from_neoc(NeocFunction::Exit)
        .from_neoc(NeocFunction::ReadInput)
        .from_neoc(NeocFunction::ShareInput);
    Module::new()
        .module("neoc", neoc)
        .function("say", say)
        .function("queue", queue)
        .function("hold", hold)
        .function("hang", hang)
        .function("start", start)
}

neoc_module::export!(module, flush: flush);
