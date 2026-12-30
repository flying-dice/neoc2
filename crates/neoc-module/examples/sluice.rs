//! A package that keeps something open for the VM that asked for it: the writing end of a pipe. `sluice.luau` beside this file has
//! what scripts load, and `sluice-native.luau` the types.
//!
//! A pipe is at its end only once its writer is closed. So who reads it, which can be another VM or a thread of the library,
//! shows when that happened.

use std::{
    cell::RefCell,
    collections::HashMap,
    io::{self, PipeReader, PipeWriter, Read, Write},
    mem,
    sync::{
        Condvar, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use neoc_module::{Coded, Methods, Module, NeocFunction, Object, ScriptObject};

/// For numbers that are unique in the process.
static OPENED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// The writers of the VM of this thread, by the numbers of their gates.
    static WRITERS: RefCell<HashMap<u32, PipeWriter>> = RefCell::default();
}

/// The readers that nobody has taken yet, of all VMs.
static READERS: Mutex<Option<HashMap<u32, Unread>>> = Mutex::new(None);

struct Unread {
    reader: PipeReader,
    has_gate: bool,
    /// Then only the [`drain`] of its [`Claim`] can take it.
    is_claimed: bool,
}

static REPORTS: Mutex<Reports> = Mutex::new(Reports {
    pending: 0,
    has_failed: false,
});
static REPORTED: Condvar = Condvar::new();

struct Reports {
    /// How many are not written yet.
    pending: u32,
    /// Whether one could not be written since the flush hook has last told of it.
    has_failed: bool,
}

/// Nothing panics while it has one of these, so neither lock is ever poisoned.
fn readers() -> MutexGuard<'static, Option<HashMap<u32, Unread>>> {
    READERS.lock().unwrap()
}

fn reports() -> MutexGuard<'static, Reports> {
    REPORTS.lock().unwrap()
}

/// Its writer is in [`WRITERS`], until the gate is closed or freed.
struct Gate {
    number: u32,
}

impl ScriptObject for Gate {
    const NAME: &'static str = "Gate";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("number", Self::number)
            .add("write", Self::write)
            .add("close", Self::close)
    }
}

impl Gate {
    fn number(&self) -> u32 {
        self.number
    }

    /// Waits while the pipe is full.
    fn write(&self, text: &str) -> Result<(), Coded> {
        WRITERS.with_borrow_mut(|writers| {
            let writer = writers
                .get_mut(&self.number)
                .ok_or_else(|| Coded::new(&io::Error::other("the gate is closed"), "closed"))?;
            let result = writer.write_all(text.as_bytes());
            result.map_err(|error| Coded::new(&error, "not_written"))
        })
    }

    fn close(&self) {
        // It is gone already if the thread is ending.
        let _ = WRITERS.try_with(|writers| writers.borrow_mut().remove(&self.number));
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.close();
        let_go(self.number, |unread| unread.has_gate = false);
    }
}

fn open() -> Result<Object<Gate>, Coded> {
    let (reader, writer) = io::pipe().map_err(|error| Coded::new(&error, "no_pipe"))?;
    let number = OPENED.fetch_add(1, Ordering::Relaxed) + 1;
    let unread = Unread {
        reader,
        has_gate: true,
        is_claimed: false,
    };
    readers().get_or_insert_default().insert(number, unread);
    WRITERS.with_borrow_mut(|writers| writers.insert(number, writer));
    Ok(Object::new(Gate { number }))
}

fn no_reader() -> Coded {
    let error = io::Error::other("there is no reader, or somebody has it");
    Coded::new(&error, "no_reader")
}

/// Changes who has the reader, if nobody has taken it yet. Without a gate and a claim nobody can find it any more, so it is closed.
fn let_go(number: u32, change: impl FnOnce(&mut Unread)) {
    let mut readers = readers();
    let Some(all) = readers.as_mut() else { return };
    if let Some(unread) = all.get_mut(&number) {
        change(unread);
        if !unread.has_gate && !unread.is_claimed {
            all.remove(&number);
        }
    }
}

/// Keeps the reader for a [`drain`], also if the gate goes before a thread runs that. If no thread ever does, the gate has it again.
struct Claim {
    number: u32,
}

impl ScriptObject for Claim {
    const NAME: &'static str = "Claim";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("number", |claim: &Self| claim.number)
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let_go(self.number, |unread| unread.is_claimed = false);
    }
}

fn claim(number: u32) -> Result<Object<Claim>, Coded> {
    let mut readers = readers();
    let unread = readers.as_mut().and_then(|all| all.get_mut(&number));
    let unread = unread.filter(|unread| !unread.is_claimed);
    unread.ok_or_else(no_reader)?.is_claimed = true;
    Ok(Object::new(Claim { number }))
}

/// With a claim or without one, as the caller has it.
fn take_reader(number: u32, is_claimed: bool) -> Result<PipeReader, Coded> {
    let mut readers = readers();
    let all = readers.as_mut().ok_or_else(no_reader)?;
    let unread = all.get(&number).ok_or_else(no_reader)?;
    if unread.is_claimed != is_claimed {
        return Err(no_reader());
    }
    Ok(all.remove(&number).ok_or_else(no_reader)?.reader)
}

fn read_to_end(mut reader: PipeReader) -> io::Result<String> {
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    Ok(text)
}

/// What gets through the gate until it is closed. It waits for that, so it is for a VM other than the one of the gate. `sluice.luau`
/// calls [`claim`] first.
fn drain(number: u32) -> Result<String, Coded> {
    let reader = take_reader(number, true)?;
    read_to_end(reader).map_err(|error| Coded::new(&error, "not_read"))
}

/// Has a thread of the library write a line to stdout once the gate is closed. The flush hook waits for that line.
fn report(number: u32) -> Result<(), Coded> {
    let (sender, receiver) = mpsc::channel();
    let thread = thread::Builder::new().spawn(move || {
        // Without one, there was none to report.
        let Ok(reader) = receiver.recv() else { return };
        let is_written = read_to_end(reader).and_then(|text| write_report(&text));
        let mut reports = reports();
        reports.pending -= 1;
        reports.has_failed |= is_written.is_err();
        REPORTED.notify_all();
    });
    // Before the reader is taken: without one, the next write to the gate can end the program.
    thread.map_err(|error| Coded::new(&error, "no_thread"))?;
    let reader = take_reader(number, false)?;
    reports().pending += 1;
    // The thread waits for it.
    let _ = sender.send(reader);
    Ok(())
}

fn write_report(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "drained: {text}")?;
    stdout.flush()
}

/// Closes what the VM of this thread has open, for the end of the program.
fn release() {
    // It is gone already if the thread is ending.
    let _ = WRITERS.try_with(|writers| writers.borrow_mut().clear());
}

/// Waits for the reports, of which one only comes once its gate is closed. One that could not be written is not out either.
fn flush(limit: Duration) -> bool {
    let waited = REPORTED.wait_timeout_while(reports(), limit, |reports| reports.pending > 0);
    let mut reports = waited.unwrap().0;
    reports.pending == 0 && !mem::take(&mut reports.has_failed)
}

fn module() -> Module {
    Module::new()
        .function("open", open)
        .function("report", report)
        .function("claim", claim)
        .from_neoc(NeocFunction::FlushOutput)
        .function_on_thread("drain", drain)
}

neoc_module::export!(module, flush: flush, release: release);
