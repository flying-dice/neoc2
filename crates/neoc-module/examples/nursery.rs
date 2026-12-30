//! A package that needs no other: it gets its tasks, VMs and Luau from `neoc`. `nursery.luau` beside this file builds on them, and
//! `nursery-native.luau` has the types.
//!
//! The library has one thing of its own to wait for: a seedling that grows on another thread until it is grown or canceled. And it
//! has `tend`, which blocks a thread without a ticket, and so asks whether anybody still waits.

use std::{
    collections::HashMap,
    fmt,
    sync::{Condvar, LazyLock, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use neoc_module::{ErrorCode, Methods, Module, NeocFunction, Object, ScriptObject, Waiting};

/// How long one call of `wait` blocks its thread at most.
const MOST_WAIT: Duration = Duration::from_millis(100);

/// How long `tend` works before it asks again whether anybody waits.
const ROUND: Duration = Duration::from_millis(10);

/// The seedlings of all VMs, by their tickets.
static NURSERY: LazyLock<Mutex<Nursery>> = LazyLock::new(Mutex::default);
static CHANGED: Condvar = Condvar::new();

#[derive(Default)]
struct Nursery {
    seedlings: HashMap<String, State>,
    /// How many were canceled while they grew.
    canceled: u32,
    /// The calls of `tend`: those that run, those that did all their time, and those that stopped as nobody waited.
    tending: u32,
    tended: u32,
    abandoned: u32,
}

enum State {
    Growing(String),
    Grown(String),
}

/// Nothing panics while it has this, so the lock is never poisoned.
fn nursery() -> MutexGuard<'static, Nursery> {
    NURSERY.lock().unwrap()
}

fn is_growing(nursery: &Nursery, ticket: &str) -> bool {
    matches!(nursery.seedlings.get(ticket), Some(State::Growing(_)))
}

/// Has its place in the nursery. However this goes, by a cancel, the collector or the end of the VM, nothing of the seedling is left.
struct Seedling {
    ticket: String,
}

impl ScriptObject for Seedling {
    const NAME: &'static str = "Seedling";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("ticket", Self::ticket).add("cancel", cancel)
    }
}

impl Seedling {
    /// For `wait`, which runs on another thread, where no object can be.
    fn ticket(&self) -> &str {
        &self.ticket
    }
}

impl Drop for Seedling {
    fn drop(&mut self) {
        let mut all = nursery();
        let state = all.seedlings.remove(&self.ticket);
        all.canceled += u32::from(matches!(state, Some(State::Growing(_))));
        CHANGED.notify_all();
    }
}

fn cancel(_seedling: Object<Seedling>) {}

fn start(name: &str, milliseconds: u32) -> Result<Object<Seedling>, NurseryError> {
    // It works for whoever has it, so nobody may guess it.
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|error| NurseryError::System(error.to_string()))?;
    let ticket = format!("{:032x}", u128::from_ne_bytes(random));

    let time = Duration::from_millis(milliseconds.into());
    let growing = State::Growing(name.to_owned());
    nursery().seedlings.insert(ticket.clone(), growing);
    let of_thread = ticket.clone();
    let started = thread::Builder::new().spawn(move || grow(&of_thread, time));
    if let Err(error) = started {
        nursery().seedlings.remove(&ticket);
        return Err(NurseryError::System(error.to_string()));
    }
    Ok(Object::new(Seedling { ticket }))
}

/// Ends early if the seedling is canceled.
fn grow(ticket: &str, time: Duration) {
    let waited = CHANGED.wait_timeout_while(nursery(), time, |all| is_growing(all, ticket));
    let mut all = waited.unwrap().0;
    if let Some(state) = all.seedlings.get_mut(ticket)
        && let State::Growing(name) = state
    {
        *state = State::Grown(format!("{name} tree"));
        CHANGED.notify_all();
    }
}

/// What has grown, or `None` if it still grows after a while. Only one call gets it.
fn wait(ticket: &str) -> Result<Option<String>, NurseryError> {
    let waited = CHANGED.wait_timeout_while(nursery(), MOST_WAIT, |all| is_growing(all, ticket));
    let mut all = waited.unwrap().0;
    if is_growing(&all, ticket) {
        return Ok(None);
    }
    match all.seedlings.remove(ticket) {
        Some(State::Grown(tree)) => Ok(Some(tree)),
        _ => Err(NurseryError::Gone),
    }
}

/// Works for so long, in short rounds. `neoc` still waits for it if only the coroutine is closed. It stops early once nobody waits,
/// such as after a limit of the host, or if the module that called it fails in `create_vm`.
fn tend(waiting: &Waiting, milliseconds: u32) {
    nursery().tending += 1;
    let start = Instant::now();
    let time = Duration::from_millis(milliseconds.into());
    let is_abandoned = loop {
        let left = time.saturating_sub(start.elapsed());
        if left.is_zero() {
            break false;
        }
        if waiting.is_over() {
            break true;
        }
        thread::sleep(left.min(ROUND));
    };
    let mut all = nursery();
    all.tending -= 1;
    all.abandoned += u32::from(is_abandoned);
    all.tended += u32::from(!is_abandoned);
}

fn running() -> u32 {
    let all = nursery();
    let growing = all.seedlings.values();
    growing
        .filter(|state| matches!(state, State::Growing(_)))
        .count() as u32
}

#[derive(Debug)]
enum NurseryError {
    /// It was canceled, or somebody has it.
    Gone,
    /// With what the system said.
    System(String),
}

impl fmt::Display for NurseryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Gone => "the seedling is gone: it was canceled, or somebody has it",
            Self::System(error) => error,
        })
    }
}

impl ErrorCode for NurseryError {
    fn code(&self) -> &str {
        match self {
            Self::Gone => "gone",
            Self::System(_) => "system",
        }
    }
}

fn module() -> Module {
    let neoc = Module::new()
        .from_neoc(NeocFunction::Spawn)
        .from_neoc(NeocFunction::Defer)
        .from_neoc(NeocFunction::Delay)
        .from_neoc(NeocFunction::Wait)
        .from_neoc(NeocFunction::Resume)
        .from_neoc(NeocFunction::DeferSelf)
        .from_neoc(NeocFunction::CreateVm)
        .from_neoc(NeocFunction::Parse)
        .from_neoc(NeocFunction::ParseExpr)
        .from_neoc(NeocFunction::CreateSpan)
        .from_neoc(NeocFunction::Compile)
        .from_neoc(NeocFunction::Load)
        .from_neoc(NeocFunction::ResolveModule)
        .from_neoc(NeocFunction::TypeOfModule);
    Module::new()
        .module("neoc", neoc)
        .function("start", start)
        .function_on_thread("wait", wait)
        .function("running", running)
        .function("canceled", || nursery().canceled)
        .function_that_can_ask("tend", tend)
        .function("tending", || nursery().tending)
        .function("tended", || nursery().tended)
        .function("abandoned", || nursery().abandoned)
}

neoc_module::export!(module);
