//! A package that needs no other: it gets its tasks, VMs and Luau from `neoc`. `nursery.luau` beside this file builds on them, and
//! `nursery-native.luau` has the types.
//!
//! The library has one thing of its own to wait for: a seedling that grows on another thread until it is grown or canceled.

use std::{
    collections::HashMap,
    fmt,
    sync::{Condvar, LazyLock, Mutex, MutexGuard},
    thread,
    time::Duration,
};

use neoc_module::{ErrorCode, Module, NeocFunction};

/// How long one call of `wait` blocks its thread at most.
const MOST_WAIT: Duration = Duration::from_millis(100);

/// The seedlings of all VMs, by their tickets.
static NURSERY: LazyLock<Mutex<Nursery>> = LazyLock::new(Mutex::default);
static CHANGED: Condvar = Condvar::new();

#[derive(Default)]
struct Nursery {
    seedlings: HashMap<String, Seedling>,
    /// How many were canceled while they grew.
    canceled: u32,
}

enum Seedling {
    Growing(String),
    Grown(String),
}

/// Nothing panics while it has this, so the lock is never poisoned.
fn nursery() -> MutexGuard<'static, Nursery> {
    NURSERY.lock().unwrap()
}

fn is_growing(nursery: &Nursery, ticket: &str) -> bool {
    matches!(nursery.seedlings.get(ticket), Some(Seedling::Growing(_)))
}

/// Returns the ticket for the seedling.
fn start(name: &str, milliseconds: u32) -> Result<String, SystemError> {
    // It works for whoever has it, so nobody may guess it.
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|error| SystemError(error.to_string()))?;
    let ticket = format!("{:032x}", u128::from_ne_bytes(random));

    let seedling = Seedling::Growing(name.to_owned());
    nursery().seedlings.insert(ticket.clone(), seedling);
    let time = Duration::from_millis(milliseconds.into());
    let grown = ticket.clone();
    let started = thread::Builder::new().spawn(move || grow(&grown, time));
    if let Err(error) = started {
        nursery().seedlings.remove(&ticket);
        return Err(SystemError(error.to_string()));
    }
    Ok(ticket)
}

/// Ends early if the seedling is canceled.
fn grow(ticket: &str, time: Duration) {
    let waited = CHANGED.wait_timeout_while(nursery(), time, |all| is_growing(all, ticket));
    let mut all = waited.unwrap().0;
    if let Some(seedling) = all.seedlings.get_mut(ticket)
        && let Seedling::Growing(name) = seedling
    {
        *seedling = Seedling::Grown(format!("{name} tree"));
        CHANGED.notify_all();
    }
}

/// What has grown, or `None` if it still grows after a while, or there is no such seedling any more. Only one call gets it.
///
/// A canceled one is no error: a coroutine that is closed still gets the error of a call that it waits for, and the script would fail with it.
fn wait(ticket: &str) -> Option<String> {
    let waited = CHANGED.wait_timeout_while(nursery(), MOST_WAIT, |all| is_growing(all, ticket));
    let mut all = waited.unwrap().0;
    match all.seedlings.remove(ticket)? {
        Seedling::Grown(tree) => Some(tree),
        growing => {
            all.seedlings.insert(ticket.to_owned(), growing);
            None
        }
    }
}

/// Throws the seedling away, and returns whether it still grew.
fn cancel(ticket: &str) -> bool {
    let mut all = nursery();
    let grew = matches!(all.seedlings.remove(ticket), Some(Seedling::Growing(_)));
    all.canceled += u32::from(grew);
    CHANGED.notify_all();
    grew
}

fn running() -> u32 {
    let all = nursery();
    let growing = all.seedlings.values();
    growing
        .filter(|seedling| matches!(seedling, Seedling::Growing(_)))
        .count() as u32
}

/// With what the system said.
#[derive(Debug)]
struct SystemError(String);

impl fmt::Display for SystemError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl ErrorCode for SystemError {
    fn code(&self) -> &str {
        "system"
    }
}

fn module() -> Module {
    let neoc = Module::new()
        .from_neoc(NeocFunction::Spawn)
        .from_neoc(NeocFunction::Defer)
        .from_neoc(NeocFunction::Delay)
        .from_neoc(NeocFunction::Wait)
        .from_neoc(NeocFunction::CreateVm)
        .from_neoc(NeocFunction::Compile)
        .from_neoc(NeocFunction::Load)
        .from_neoc(NeocFunction::ResolveModule)
        .from_neoc(NeocFunction::TypeOfModule);
    Module::new()
        .module("neoc", neoc)
        .function("start", start)
        .function_on_thread("wait", wait)
        .function("cancel", cancel)
        .function("running", running)
        .function("canceled", || nursery().canceled)
}

neoc_module::export!(module);
