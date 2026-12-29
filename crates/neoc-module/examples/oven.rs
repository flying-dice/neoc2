//! A package with something that stays open while scripts wait for it: ovens that take long for each loaf. `oven.luau` beside this file
//! joins its calls, and `oven-native.luau` has the types.
//!
//! A method starts an operation in the runtime of this library and returns a ticket, and a function on another thread waits for the
//! result. So an operation can use what the oven has open, without the oven ever leaving the thread of its script.

use std::{
    collections::HashMap,
    fmt, io, mem,
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use neoc_module::{ErrorCode, Methods, Module, Object, ScriptObject};
use tokio::{
    runtime::{Builder, Handle, Runtime},
    task::AbortHandle,
    time::{self, Interval, MissedTickBehavior},
};

/// What an oven has open works only in the runtime that it was opened in, so there is one for the library, for all its life.
static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(1)
        .enable_time()
        .build()
});

/// By their tickets, for all VMs.
static OPERATIONS: LazyLock<Mutex<HashMap<String, Arc<Operation>>>> = LazyLock::new(Mutex::default);

/// How many ovens are closed, and how many loaves they have finished, of all VMs.
static CLOSED: AtomicU32 = AtomicU32::new(0);
static BAKED: AtomicU32 = AtomicU32::new(0);

/// At one time, for one oven.
const MOST_OPERATIONS: usize = 16;
/// After this, a result that nobody has fetched makes room for another operation.
const KEPT: Duration = Duration::from_secs(10);
/// How long one call of `wait` blocks its thread at most.
const MOST_WAIT: Duration = Duration::from_millis(500);

/// What stays open, such as a connection would.
struct Heat {
    interval: Interval,
    baked: u32,
}

impl Heat {
    fn bake(&mut self, name: &str) -> Result<String, BakeError> {
        if name.is_empty() {
            return Err(BakeError::NothingToBake);
        }
        self.baked += 1;
        BAKED.fetch_add(1, Ordering::Relaxed);
        Ok(format!("{name} loaf {}", self.baked))
    }
}

impl Drop for Heat {
    fn drop(&mut self) {
        CLOSED.fetch_add(1, Ordering::Relaxed);
    }
}

struct Oven {
    runtime: Handle,
    /// An operation has it for itself while it bakes.
    heat: Arc<tokio::sync::Mutex<Heat>>,
    /// Those that have not ended, and those whose result nobody has fetched.
    operations: Vec<(String, Arc<Operation>)>,
}

impl ScriptObject for Oven {
    const NAME: &'static str = "Oven";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("start", Self::start).add("close", close)
    }
}

impl Oven {
    /// Returns the ticket for the result.
    fn start(&mut self, name: &str, ticks: u32, milliseconds: u32) -> Result<String, BakeError> {
        self.forget_what_is_over();
        if self.operations.len() >= MOST_OPERATIONS {
            return Err(BakeError::Full);
        }
        // It works for whoever has it, so nobody may guess it.
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|error| BakeError::System(error.to_string()))?;
        let ticket = format!("{:032x}", u128::from_ne_bytes(random));

        let operation = Arc::new(Operation::default());
        let limit = Duration::from_millis(milliseconds.into());
        let task = bake(
            Pending(operation.clone()),
            self.heat.clone(),
            name.to_owned(),
            ticks,
            limit,
        );
        let task = self.runtime.spawn(task).abort_handle();
        operation.task.get_or_init(|| task);
        operations().insert(ticket.clone(), operation.clone());
        self.operations.push((ticket.clone(), operation));
        Ok(ticket)
    }

    fn forget_what_is_over(&mut self) {
        self.operations.retain(|(ticket, operation)| {
            let is_over = operation.is_over();
            if is_over {
                operations().remove(ticket);
            }
            !is_over
        });
    }
}

/// However the oven goes, by a close, the collector or the end of the VM. This waits for nothing: the runtime closes what was open once
/// no task has it any more.
impl Drop for Oven {
    fn drop(&mut self) {
        for (ticket, operation) in &self.operations {
            operations().remove(ticket);
            operation.end(BakeError::Gone);
        }
    }
}

fn close(_oven: Object<Oven>) {}

fn open() -> Result<Object<Oven>, BakeError> {
    let runtime = RUNTIME.as_ref();
    let runtime = runtime.map_err(|error| BakeError::System(error.to_string()))?;
    let _inside = runtime.enter();
    let mut interval = time::interval(Duration::from_millis(10));
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    Ok(Object::new(Oven {
        runtime: runtime.handle().clone(),
        heat: Arc::new(tokio::sync::Mutex::new(Heat { interval, baked: 0 })),
        operations: Vec::new(),
    }))
}

/// What the task of an operation and those who wait for it share. The state alone says how it stands, and only its first result counts.
#[derive(Default)]
struct Operation {
    state: Mutex<State>,
    changed: Condvar,
    task: OnceLock<AbortHandle>,
}

#[derive(Default)]
enum State {
    #[default]
    Baking,
    Ready(Result<String, BakeError>, Instant),
    Taken,
}

impl Operation {
    /// Makes the result only if there is none yet, and returns whether that was so.
    fn finish(&self, result: impl FnOnce() -> Result<String, BakeError>) -> bool {
        let mut state = self.state.lock().unwrap();
        let is_first = matches!(*state, State::Baking);
        if is_first {
            *state = State::Ready(result(), Instant::now());
            self.changed.notify_all();
        }
        is_first
    }

    /// Ends an operation that still runs with this error, and returns whether it did. The task cannot finish it after this, however long it
    /// takes to stop.
    fn end(&self, error: BakeError) -> bool {
        let has_ended = self.finish(|| Err(error));
        if has_ended && let Some(task) = self.task.get() {
            task.abort();
        }
        has_ended
    }

    fn is_over(&self) -> bool {
        match &*self.state.lock().unwrap() {
            State::Baking => false,
            State::Ready(_, since) => since.elapsed() > KEPT,
            State::Taken => true,
        }
    }
}

/// What the task has of its operation. So nobody waits for ever, even if the task panics.
struct Pending(Arc<Operation>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.finish(|| Err(BakeError::Gone));
    }
}

async fn bake(
    pending: Pending,
    heat: Arc<tokio::sync::Mutex<Heat>>,
    name: String,
    ticks: u32,
    limit: Duration,
) {
    // With the wait for the oven.
    let heated = time::timeout(limit, async {
        let mut heat = heat.lock().await;
        heat.interval.reset();
        for _ in 0..ticks {
            heat.interval.tick().await;
        }
        heat
    });
    let heated = heated.await;
    let result = || heated.map_err(|_| BakeError::TooLong)?.bake(&name);
    pending.0.finish(result);
}

/// Nothing panics while it has this or the state of an operation, so neither lock is ever poisoned.
fn operations() -> MutexGuard<'static, HashMap<String, Arc<Operation>>> {
    OPERATIONS.lock().unwrap()
}

/// The result of an operation, or `None` if it still runs after a while. Only one call gets the result.
fn wait(ticket: &str) -> Result<Option<String>, BakeError> {
    let operation = operations().get(ticket).cloned().ok_or(BakeError::Gone)?;
    let state = operation.state.lock().unwrap();
    let is_baking = |state: &mut State| matches!(state, State::Baking);
    let waited = operation
        .changed
        .wait_timeout_while(state, MOST_WAIT, is_baking);
    let mut state = waited.unwrap().0;
    if is_baking(&mut state) {
        return Ok(None);
    }
    let State::Ready(result, _) = mem::replace(&mut *state, State::Taken) else {
        return Err(BakeError::Gone);
    };
    drop(state);
    operations().remove(ticket);
    result.map(Some)
}

/// Whether this has ended an operation that still ran.
fn cancel(ticket: &str) -> bool {
    let operation = operations().get(ticket).cloned();
    operation.is_some_and(|operation| operation.end(BakeError::Canceled))
}

#[derive(Debug)]
enum BakeError {
    Full,
    NothingToBake,
    TooLong,
    Canceled,
    /// The oven was closed, or the result was fetched or kept for too long. A closed oven leaves no ticket, so a `wait` that comes later
    /// cannot tell these apart.
    Gone,
    /// With what the system said.
    System(String),
}

impl fmt::Display for BakeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Full => "the oven is full",
            Self::NothingToBake => "there is nothing to bake",
            Self::TooLong => "the loaf takes too long",
            Self::Canceled => "the loaf was canceled",
            Self::Gone => "the loaf is gone: its oven was closed, or somebody has it",
            Self::System(error) => error,
        })
    }
}

impl ErrorCode for BakeError {
    fn code(&self) -> &str {
        match self {
            Self::Full => "full",
            Self::NothingToBake => "nothing_to_bake",
            Self::TooLong => "too_long",
            Self::Canceled => "canceled",
            Self::Gone => "gone",
            Self::System(_) => "system",
        }
    }
}

/// Apart from `export!`, so that the tests of `luau-vm` can have it too.
pub fn module() -> Module {
    Module::new()
        .function("open", open)
        .function_on_thread("wait", wait)
        .function("cancel", cancel)
        .function("closed", || CLOSED.load(Ordering::Relaxed))
        .function("baked", || BAKED.load(Ordering::Relaxed))
}

neoc_module::export!(module);
