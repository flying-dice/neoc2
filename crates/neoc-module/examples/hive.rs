//! A package around `async fn`s whose futures are not `Send`, because they use a `thread_local!`: hives that stay open on the thread of
//! their script. `hive.luau` beside this file joins its calls, and `hive-native.luau` has the types.
//!
//! `oven` runs its operations in the runtime of the library, which these cannot go to. So a call is an object that keeps the future, and
//! only the script's thread polls it. A function on another thread waits until the future wants to be polled again. So a future that
//! nobody polls stands still.

use std::{
    collections::HashMap,
    fmt,
    future::Future,
    io,
    pin::Pin,
    rc::Rc,
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicU32, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, ThreadId},
    time::Duration,
};

use neoc_module::{ErrorCode, Methods, Module, NeocFunction, Object, ScriptObject};
use tokio::runtime::{Builder, Runtime};

/// Stands for an ordinary `async` crate, which knows nothing of `neoc`.
mod bees {
    use std::{
        cell::RefCell,
        collections::HashMap,
        marker::PhantomData,
        sync::atomic::{AtomicU32, Ordering},
        time::Duration,
    };

    use tokio::{sync::watch, time};

    /// How many hives are opened and closed, of all threads.
    pub static OPENED: AtomicU32 = AtomicU32::new(0);
    pub static CLOSED: AtomicU32 = AtomicU32::new(0);

    const TICK: Duration = Duration::from_millis(10);

    thread_local! {
        static HIVES: RefCell<Hives> = RefCell::default();
    }

    #[derive(Default)]
    struct Hives {
        /// The numbers count per thread, so two threads both have a hive 1.
        last: usize,
        open: HashMap<usize, Colony>,
    }

    struct Colony {
        name: String,
        loads: u32,
        /// Goes with the colony, which tells those who wait.
        closing: watch::Sender<()>,
    }

    impl Drop for Colony {
        fn drop(&mut self) {
            CLOSED.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[derive(Debug)]
    pub enum HiveError {
        Gone,
    }

    /// A future that holds one across an `await` is not `Send`, so it stays on the thread that has the hives.
    struct OnItsThread(PhantomData<*const ()>);

    /// So that rustc keeps it to the end of the function, and with it in the future.
    impl Drop for OnItsThread {
        fn drop(&mut self) {}
    }

    /// Takes a hive away again if the future that opens it is dropped.
    struct Opening(Option<usize>);

    impl Drop for Opening {
        fn drop(&mut self) {
            if let Some(hive) = self.0 {
                abandon(hive);
            }
        }
    }

    pub async fn open(name: String) -> Result<usize, HiveError> {
        let _on_its_thread = OnItsThread(PhantomData);
        let number = HIVES.with_borrow_mut(|hives| {
            hives.last += 1;
            let colony = Colony {
                name,
                loads: 0,
                closing: watch::Sender::new(()),
            };
            hives.open.insert(hives.last, colony);
            hives.last
        });
        OPENED.fetch_add(1, Ordering::Relaxed);
        let mut opening = Opening(Some(number));
        time::sleep(TICK).await;
        opening.0 = None;
        Ok(number)
    }

    pub async fn gather(hive: usize, ticks: u32) -> Result<String, HiveError> {
        let _on_its_thread = OnItsThread(PhantomData);
        let mut closed = HIVES.with_borrow(|hives| {
            let colony = hives.open.get(&hive).ok_or(HiveError::Gone)?;
            Ok(colony.closing.subscribe())
        })?;
        // It ends early only once the hive is closed.
        if time::timeout(TICK * ticks, closed.changed()).await.is_ok() {
            return Err(HiveError::Gone);
        }
        HIVES.with_borrow_mut(|hives| {
            let colony = hives.open.get_mut(&hive).ok_or(HiveError::Gone)?;
            colony.loads += 1;
            Ok(format!(
                "{} load {} in hive {hive}",
                colony.name, colony.loads
            ))
        })
    }

    pub async fn close(hive: usize) -> Result<(), HiveError> {
        let _on_its_thread = OnItsThread(PhantomData);
        let colony = HIVES.with_borrow_mut(|hives| hives.open.remove(&hive));
        let colony = colony.ok_or(HiveError::Gone)?;
        time::sleep(TICK).await;
        drop(colony);
        Ok(())
    }

    /// Closes a hive at once, if it is open. It does nothing if the thread ends, which closes all of its hives.
    pub fn abandon(hive: usize) {
        let _ = HIVES.try_with(|hives| hives.borrow_mut().open.remove(&hive));
    }

    /// Does not compile once one of the futures is `Send`, because then both implementations fit.
    const _: fn() = || {
        trait NotSend<Which> {
            fn check(&self) {}
        }
        impl<T> NotSend<()> for T {}
        impl<T: Send> NotSend<u8> for T {}
        open(String::new()).check();
        gather(0, 0).check();
        close(0).check();
    };
}

/// Only timers: no future runs in it.
static RUNTIME: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(1)
        .enable_time()
        .build()
});

/// The signals of the calls that are still there, by their tickets, for all VMs.
static CALLS: LazyLock<Mutex<HashMap<String, Arc<Signal>>>> = LazyLock::new(Mutex::default);

/// How many calls were dropped before they had a result.
static UNFINISHED: AtomicU32 = AtomicU32::new(0);
/// How often a future was polled or dropped on another thread than the one that made it. It stays 0.
static STRAYS: AtomicU32 = AtomicU32::new(0);

/// At one time, for one hive.
const MOST_CALLS: usize = 16;
/// How long one call of `wait` blocks its thread at most.
const MOST_WAIT: Duration = Duration::from_millis(500);

/// Says that a future wants to be polled. It has nothing of the VM or of the future, so it can be on any thread.
#[derive(Default)]
struct Signal {
    is_set: Mutex<bool>,
    changed: Condvar,
}

impl Signal {
    fn set(&self) {
        *self.is_set.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn clear(&self) {
        *self.is_set.lock().unwrap() = false;
    }

    /// Returns whether it is set, after a while at most. It stays set, so a wake before the wait is not lost.
    fn wait(&self) -> bool {
        let is_set = self.is_set.lock().unwrap();
        let waited = self
            .changed
            .wait_timeout_while(is_set, MOST_WAIT, |is_set| !*is_set);
        *waited.unwrap().0
    }
}

impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.set();
    }
}

type Boxed<T> = Pin<Box<dyn Future<Output = Result<T, Error>>>>;

/// One call of an `async fn`, which stays on the thread of its VM.
struct Call<T> {
    ticket: String,
    signal: Arc<Signal>,
    /// Until it has its result, or has panicked.
    future: Option<Boxed<T>>,
    thread: ThreadId,
}

impl<T: 'static> Call<T> {
    fn new(
        future: impl Future<Output = Result<T, Error>> + 'static,
    ) -> Result<Object<Self>, Error> {
        // Whoever has it can wait for this call, so nobody may guess it.
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|error| Error::System(error.to_string()))?;
        let ticket = format!("{:032x}", u128::from_ne_bytes(random));
        let signal = Arc::new(Signal::default());
        calls().insert(ticket.clone(), signal.clone());
        Ok(Object::new(Self {
            ticket,
            signal,
            future: Some(Box::pin(future)),
            thread: thread::current().id(),
        }))
    }

    fn ticket(&self) -> &str {
        &self.ticket
    }

    /// Polls the future once, and returns its result if it has one now.
    fn answer(&mut self) -> Result<Option<T>, Error> {
        self.check_thread();
        // Timers need it, also while the future is dropped, which happens before this is gone.
        let _inside = runtime()?.enter();
        // Out of its place, so that one that panics is not polled again.
        let mut future = self.future.take().ok_or(Error::Over)?;
        // Before the poll, so that a wake during it counts.
        self.signal.clear();
        let waker = Waker::from(self.signal.clone());
        match future.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(result) => result.map(Some),
            Poll::Pending => {
                self.future = Some(future);
                Ok(None)
            }
        }
    }
}

impl<T> Call<T> {
    fn check_thread(&self) {
        if thread::current().id() != self.thread {
            STRAYS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// However the call goes, by a cancel, the collector or the end of the VM.
impl<T> Drop for Call<T> {
    fn drop(&mut self) {
        calls().remove(&self.ticket);
        if let Some(future) = self.future.take() {
            UNFINISHED.fetch_add(1, Ordering::Relaxed);
            self.check_thread();
            let _inside = runtime().map(Runtime::enter);
            drop(future);
        }
        // Who waits finds it gone.
        self.signal.set();
    }
}

fn cancel<T: 'static>(_call: Object<Call<T>>)
where
    Call<T>: ScriptObject,
{
}

impl ScriptObject for Call<Object<Hive>> {
    const NAME: &'static str = "Opening";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("ticket", Self::ticket)
            .add("poll", Self::answer)
            .add("cancel", cancel::<Object<Hive>>)
    }
}

impl ScriptObject for Call<String> {
    const NAME: &'static str = "Gathering";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("ticket", Self::ticket)
            .add("poll", Self::answer)
            .add("cancel", cancel::<String>)
    }
}

impl ScriptObject for Call<()> {
    const NAME: &'static str = "Closing";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        // It has no result, so this only says whether it is done.
        let is_done = |call: &mut Self| call.answer().map(|answer| answer.is_some());
        methods
            .add("ticket", Self::ticket)
            .add("poll", is_done)
            .add("cancel", cancel::<()>)
    }
}

/// What a script has instead of the number of a hive, which means something only on its thread.
struct Hive {
    number: usize,
    /// Each gathering that runs has a clone.
    gatherings: Rc<()>,
}

impl ScriptObject for Hive {
    const NAME: &'static str = "Hive";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("gather", Self::gather).add("close", close)
    }
}

impl Hive {
    fn gather(&self, ticks: u32) -> Result<Object<Call<String>>, Error> {
        if Rc::strong_count(&self.gatherings) > MOST_CALLS {
            return Err(Error::Full);
        }
        let (number, running) = (self.number, self.gatherings.clone());
        Call::new(async move {
            let _running = running;
            Ok(bees::gather(number, ticks).await?)
        })
    }
}

/// However the hive goes. After a `close` there is nothing left to do.
impl Drop for Hive {
    fn drop(&mut self) {
        bees::abandon(self.number);
    }
}

fn close(hive: Object<Hive>) -> Result<Object<Call<()>>, Error> {
    let hive = hive.into_inner();
    Call::new(async move {
        // All of it, so that a call that is dropped unpolled closes the hive too.
        let hive = hive;
        Ok(bees::close(hive.number).await?)
    })
}

fn open(name: &str) -> Result<Object<Call<Object<Hive>>>, Error> {
    let name = name.to_owned();
    Call::new(async move {
        let number = bees::open(name).await?;
        Ok(Object::new(Hive {
            number,
            gatherings: Rc::default(),
        }))
    })
}

/// Waits until the call wants to be polled or is gone, for a while at most. Returns whether that is so.
fn wait(ticket: &str) -> bool {
    let signal = calls().get(ticket).cloned();
    signal.is_none_or(|signal| signal.wait())
}

fn runtime() -> Result<&'static Runtime, Error> {
    let runtime = RUNTIME.as_ref();
    runtime.map_err(|error| Error::System(error.to_string()))
}

/// Nothing panics while it has this or a signal, so neither lock is ever poisoned.
fn calls() -> MutexGuard<'static, HashMap<String, Arc<Signal>>> {
    CALLS.lock().unwrap()
}

#[derive(Debug)]
enum Error {
    /// The hive was closed.
    Gone,
    Full,
    /// The call has given its result, or has failed.
    Over,
    /// With what the system said.
    System(String),
}

impl From<bees::HiveError> for Error {
    fn from(error: bees::HiveError) -> Self {
        match error {
            bees::HiveError::Gone => Self::Gone,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Gone => "the hive is closed",
            Self::Full => "the hive is busy",
            Self::Over => "the call is over",
            Self::System(error) => error,
        })
    }
}

impl ErrorCode for Error {
    fn code(&self) -> &str {
        match self {
            Self::Gone => "gone",
            Self::Full => "full",
            Self::Over => "over",
            Self::System(_) => "system",
        }
    }
}

/// Apart from `export!`, so that the tests of `luau-vm` can have it too.
pub fn module() -> Module {
    Module::new()
        .function("open", open)
        .function_on_thread("wait", wait)
        // `hive.luau` polls in a coroutine of its own.
        .from_neoc(NeocFunction::Spawn)
        .from_neoc(NeocFunction::Defer)
        .function("opened", || bees::OPENED.load(Ordering::Relaxed))
        .function("closed", || bees::CLOSED.load(Ordering::Relaxed))
        .function("unfinished", || UNFINISHED.load(Ordering::Relaxed))
        .function("strays", || STRAYS.load(Ordering::Relaxed))
}

// The tests of `luau-vm` have `oven` too, and one program can export only one module.
#[cfg(not(test))]
neoc_module::export!(module);
