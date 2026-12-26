//! The end of a run: when it comes, why, and the ways to wait for something until then.
//!
//! A run is over once, for the first reason that comes up. Whatever holds up a script waits with a function of [`RunEnd`], and so ends with the run,
//! at once and without looking at a clock. What such a wait brings can only be used if the run is not over. How the run went is not said here, but
//! in [`Outcome`](crate::worker::Outcome).
//!
//! `clippy.toml` refuses the ways of the standard library to wait. These can hold up a script too, and no lint sees them:
//! - A function of Rust that blocks. Nothing ends it. The end of a run waits for [`LONGEST_CLEANUP`] for the threads of its workers.
//! - `print`, while a question is open. It waits for a lock of C, which the question holds. That ends with its run.
//! - A question at the terminal of `neoc`. It only reads once there is something, or on a thread that it can leave behind.
//! - Any output, after somebody has stopped the terminal with Ctrl+S. Only they can let it go on.
//! - Luau's compiler, and functions of Luau that take long. These end by themselves.
//! - The script in a `.config.luau`. It has a VM and 2 seconds of its own.
//! - The thread that joins that of a worker. It can wait for ever, but nobody waits for it for longer than [`LONGEST_CLEANUP`].
//!
//! # Locks
//!
//! Each run has one lock, over its state and the runs below it. A wait looks whether the run is over and signs up in one go under that
//! lock, and so does a new run below. So no wait misses the end, and neither does a run. Nothing blocks while it holds the lock, and
//! nothing holds two of them: a run that ends lets go of its own before it wakes anybody and ends those below.

use std::{
    ffi::c_int,
    future::poll_fn,
    io, mem,
    pin::pin,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
        atomic::{AtomicBool, AtomicPtr, Ordering, fence},
    },
    task::{Context, Poll, Wake},
    thread::{self, Thread},
    time::{Duration, Instant},
};

use luau_sys::*;
use tokio::sync::Notify;

use crate::{
    limits::{self, interrupt_of},
    state::raise,
    tasks::with_tasks,
    watchdog::Alarm,
};

/// When a run of a script is over, for all that waits on its behalf.
///
/// Those of a script and its workers form a tree: when one is over, so are all below it, but not those above. A host can put one above the runs of a
/// [`Vm`](crate::Vm), and so end them: see [`Vm::end_with`](crate::Vm::end_with).
///
/// ```
/// use luau_vm::{RunEnd, Vm};
///
/// let program = RunEnd::new();
/// let mut vm = Vm::new()?;
/// vm.end_with(&program);
/// # let ending = program.clone();
/// std::thread::spawn(move || program.end());
/// assert!(vm.run(c"=example", b"while true do pcall(error) end").is_err());
/// # assert!(ending.is_over());
/// # Ok::<(), luau_vm::Error>(())
/// ```
#[derive(Clone, Default)]
pub struct RunEnd(Arc<Node>);

#[derive(Default)]
struct Node {
    parent: Option<RunEnd>,
    state: Mutex<State>,
    /// If the time of the run is limited.
    deadline: OnceLock<Instant>,
    /// Wakes all that wait when the run is over. They sign up under the lock of the state.
    has_ended: Notify,
    /// See [`RunEnd::has_told_script`].
    has_told_script: AtomicBool,
}

#[derive(Default)]
struct State {
    /// Set once. Each run below is over a moment later.
    end: Option<(Reason, Instant)>,
    below: Vec<Weak<Node>>,
    /// Luau's `interrupt`, from [`RunEnd::attach`] to [`RunEnd::detach`].
    interrupt: Option<&'static AtomicPtr<()>>,
}

/// Why a run is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reason {
    /// Nothing of the script is left to run. After an error of its own, that is when its cleanup is done.
    Finished,
    /// Its time or memory. The limiter has the text.
    Limit,
    /// Somebody else has ended it: the run above is over, a worker has failed, this one could not start, or it was the host.
    Stopped,
}

/// Why something that a script waited for did not come.
#[derive(Debug, PartialEq)]
pub(crate) enum NotDone {
    TimeIsUp,
    RunIsOver,
}

/// At most an error handler of the script sees it, before the end stops that too. Its host gets the reason.
pub(crate) const MUST_END: &str = "the script must end";

/// How long to wait for the workers of a run after its end. Luau code ends at once. But nothing can stop a function of Rust that blocks, such as one that
/// sleeps or reads. The thread of that ends when it returns, or with the program.
const LONGEST_CLEANUP: Duration = Duration::from_secs(5);

impl RunEnd {
    pub fn new() -> Self {
        Self::default()
    }

    /// For a run that is over when this one is, at the latest.
    pub(crate) fn below(&self) -> Self {
        let new = Self(Arc::new(Node {
            parent: Some(self.clone()),
            ..Node::default()
        }));
        let mut state = self.lock();
        if state.end.is_some() {
            drop(state);
            new.end();
        } else {
            state.below.retain(|node| node.strong_count() > 0);
            state.below.push(Arc::downgrade(&new.0));
        }
        new
    }

    /// Whether this is that one, or below it.
    pub(crate) fn is_within(&self, other: &Self) -> bool {
        let mut next = Some(self);
        while let Some(end) = next {
            if Arc::ptr_eq(&end.0, &other.0) {
                return true;
            }
            next = end.0.parent.as_ref();
        }
        false
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the run, whatever its script is doing or waiting for, and all runs below. Waits for nothing. The script cannot catch it.
    pub fn end(&self) {
        self.end_for(Reason::Stopped);
    }

    /// Does nothing if there is a reason already.
    pub(crate) fn end_for(&self, reason: Reason) {
        let now = Instant::now();
        let mut below = self.end_this(reason, now);
        while let Some(node) = below.pop() {
            if let Some(node) = node.upgrade() {
                below.append(&mut Self(node).end_this(Reason::Stopped, now));
            }
        }
    }

    /// Returns those below, which have to end too.
    fn end_this(&self, reason: Reason, now: Instant) -> Vec<Weak<Node>> {
        let mut state = self.lock();
        if state.end.is_some() {
            return Vec::new();
        }
        state.end = Some((reason, now));
        if reason != Reason::Finished
            && let Some(interrupt) = state.interrupt
        {
            interrupt.store(RAISE_END, Ordering::Release);
        }
        let below = mem::take(&mut state.below);
        // What this wakes can belong to a host, and may look at this again at once.
        drop(state);
        self.0.has_ended.notify_waiters();
        below
    }

    /// Whether the run is over, so that nobody needs what is done for it.
    pub fn is_over(&self) -> bool {
        self.lock_after_deadline().end.is_some()
    }

    /// The watchdog may need a moment, in which the script could do something.
    pub(crate) fn end_if_past_deadline(&self) {
        if self.is_past_deadline() {
            self.end_for(Reason::Limit);
        }
    }

    fn lock_after_deadline(&self) -> MutexGuard<'_, State> {
        self.end_if_past_deadline();
        self.lock()
    }

    pub(crate) fn reason(&self) -> Option<Reason> {
        self.lock().end.map(|(reason, _)| reason)
    }

    /// Ends the run at this time, unless what this returns is dropped before. Only the first call counts.
    pub(crate) fn end_at(&self, time: Instant) -> io::Result<Alarm> {
        let time = *self.0.deadline.get_or_init(|| time);
        Alarm::new(time, self.clone())
    }

    pub(crate) fn is_past_deadline(&self) -> bool {
        let deadline = self.0.deadline.get();
        deadline.is_some_and(|deadline| *deadline <= Instant::now())
    }

    /// Until when to wait for what the run has left. `None` before its end.
    pub(crate) fn end_of_cleanup(&self) -> Option<Instant> {
        self.lock().end.map(|(_, at)| at + LONGEST_CLEANUP)
    }

    pub(crate) fn is_cleanup_over(&self) -> bool {
        self.end_of_cleanup()
            .is_some_and(|last| last <= Instant::now())
    }

    /// Lets the end of the run stop the script of a VM, wherever that is and whatever it catches.
    ///
    /// # Safety
    /// `l` must belong to an open [`Vm`](crate::Vm) whose tasks have this. Call [`detach`](Self::detach) when its script has ended.
    pub(crate) unsafe fn attach(&self, l: *mut lua_State) {
        // SAFETY: as above, so nothing uses it after the VM.
        let interrupt = unsafe { interrupt_of(l) };
        let mut state = self.lock();
        state.interrupt = Some(interrupt);
        if state.end.is_some() {
            interrupt.store(RAISE_END, Ordering::Release);
        }
    }

    pub(crate) fn detach(&self) {
        self.lock().interrupt = None;
    }

    /// Whether the script has got an error because the run is over. What goes wrong in it from then on comes of that.
    pub(crate) fn has_told_script(&self) -> bool {
        self.0.has_told_script.load(Ordering::Relaxed)
    }

    /// For an error that the script gets because the run is over. There are only two: from a wait that the end cut short, and that of [`raise_end`].
    fn tell_script(&self) {
        self.0.has_told_script.store(true, Ordering::Relaxed);
    }

    /// Only what the script hears from here on counts for [`Self::has_told_script`].
    pub(crate) fn forget_told_script(&self) {
        self.0.has_told_script.store(false, Ordering::Relaxed);
    }

    /// Waits for the end.
    pub async fn over(&self) {
        let has_ended = {
            let state = self.lock_after_deadline();
            if state.end.is_some() {
                return;
            }
            // From here on it hears of the end, also before the first poll.
            self.0.has_ended.notified()
        };
        has_ended.await;
    }

    /// The result of this, or nothing if the run is over first.
    pub async fn unless_over<T>(&self, result: impl Future<Output = T>) -> Option<T> {
        let (mut over, mut result) = (pin!(self.over()), pin!(result));
        poll_fn(|context| {
            if over.as_mut().poll(context).is_ready() {
                return Poll::Ready(None);
            }
            result.as_mut().poll(context).map(Some)
        })
        .await
    }

    /// What the script has waited for in another way, or nothing if the run is over by now. The script then has to get an error.
    /// At most an error handler of it sees that.
    pub(crate) fn accept<T>(&self, result: T) -> Option<T> {
        if self.is_over() {
            self.tell_script();
            return None;
        }
        Some(result)
    }

    /// Holds up this thread until this has a result. Returns nothing if the run is over by then. The script then has to get an error. At
    /// most an error handler of it sees that, before the end stops it, and the host gets the reason instead.
    ///
    /// This has no runtime, so `result` must be of something that needs none, such as a channel.
    pub fn wait<T>(&self, result: impl Future<Output = T>) -> Option<T> {
        self.wait_until(None, result).ok()
    }

    /// As [`Self::wait`], but also not longer than until this time.
    pub(crate) fn wait_until<T>(
        &self,
        last: Option<Instant>,
        result: impl Future<Output = T>,
    ) -> Result<T, NotDone> {
        let result = block_on(last, self.unless_over(result)).ok_or(NotDone::TimeIsUp)?;
        self.accept(result).flatten().ok_or(NotDone::RunIsOver)
    }

    /// Holds up this thread until this has a result, for what a run that is over has left. All waits for that end at the same time.
    pub(crate) fn wait_for_cleanup(&self, result: impl Future<Output = ()>) {
        block_on(self.end_of_cleanup(), result);
    }
}

/// Holds up this thread until this has a result, or until this time. For a script, use [`RunEnd::wait`].
#[expect(clippy::disallowed_methods, reason = "all others wait with this")]
pub(crate) fn block_on<T>(last: Option<Instant>, result: impl Future<Output = T>) -> Option<T> {
    struct Unpark(Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Arc::new(Unpark(thread::current())).into();
    let mut context = Context::from_waker(&waker);
    let mut result = pin!(result);
    loop {
        if let Poll::Ready(result) = result.as_mut().poll(&mut context) {
            return Some(result);
        }
        let Some(last) = last else {
            thread::park();
            continue;
        };
        let time_left = last.saturating_duration_since(Instant::now());
        if time_left.is_zero() {
            return None;
        }
        thread::park_timeout(time_left);
    }
}

/// [`raise_end`], as Luau holds it. Nothing takes its place until the script has ended.
const RAISE_END: *mut () = raise_end as *mut ();

/// Once this is set, Luau raises an error wherever the script is, and again if it catches that. `phase` is as for the one in `limits.rs`.
unsafe extern "C-unwind" fn raise_end(l: *mut lua_State, phase: c_int) {
    // Luau has read this without an order. With this, the reason is visible here too.
    fence(Ordering::Acquire);
    // SAFETY: Luau calls this in a call of the script, or in a step of a collection, where an error must not come.
    unsafe {
        if phase >= 0 {
            limits::at_collection_step(l, phase);
            return;
        }
        let is_limit = with_tasks(l, |tasks| {
            tasks.end.tell_script();
            tasks.end.reason() == Some(Reason::Limit)
        });
        if is_limit {
            limits::raise_for_limit(l);
        }
        lua_rawcheckstack(l, 2);
        raise(l, MUST_END)
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::*;

    #[test]
    fn an_end_reaches_all_below_and_none_above() {
        let top = RunEnd::new();
        let (middle, other) = (top.below(), top.below());
        let bottom = middle.below();
        middle.end_for(Reason::Finished);
        assert!(middle.is_over() && bottom.is_over());
        assert!(!top.is_over() && !other.is_over());
        assert!(middle.below().is_over());
        assert!(bottom.is_within(&top) && !bottom.is_within(&other));
        assert_eq!(bottom.reason(), Some(Reason::Stopped));
        // Also one that nothing above holds any more.
        drop(other);
        let last = top.below().below();
        top.end();
        assert!(last.is_over());
    }

    #[test]
    fn the_first_reason_counts() {
        let end = RunEnd::new();
        end.end_for(Reason::Limit);
        end.end_for(Reason::Finished);
        assert_eq!(end.reason(), Some(Reason::Limit));
    }

    #[test]
    fn a_wait_ends_with_the_run() {
        let end = RunEnd::new();
        let above = RunEnd::new();
        let below = above.below();
        let timed = RunEnd::new();
        let _alarm = timed
            .end_at(Instant::now() + Duration::from_millis(20))
            .unwrap();
        thread::scope(|scope| {
            let waits = [&end, &below, &timed].map(|end| scope.spawn(|| end.wait(pending::<()>())));
            thread::sleep(Duration::from_millis(10));
            end.end();
            above.end_for(Reason::Finished);
            for wait in waits {
                assert_eq!(wait.join().unwrap(), None);
            }
        });
        assert!(end.has_told_script() && timed.has_told_script());
        // Nothing starts after it either, and what has come by then is of no use.
        assert_eq!(end.wait(async { 1 }), None);
        assert_eq!(end.accept(1), None);
    }

    /// Otherwise a wait that begins as the run ends would go on for ever.
    #[test]
    fn neither_a_wait_nor_a_run_misses_an_end_at_the_same_time() {
        for _ in 0..500 {
            let end = RunEnd::new();
            thread::scope(|scope| {
                let wait = scope.spawn(|| end.wait(pending::<()>()));
                let below = scope.spawn(|| end.below().wait(pending::<()>()));
                end.end();
                assert_eq!((wait.join().unwrap(), below.join().unwrap()), (None, None));
            });
        }
    }

    /// The end of a run waits like this for its workers.
    #[test]
    fn a_wait_after_the_end_is_not_cut_short() {
        let end = RunEnd::new();
        end.end();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(Duration::from_millis(10));
                sender.send(()).unwrap();
            });
            end.wait_for_cleanup(async { receiver.await.unwrap() });
        });
        assert!(start.elapsed() >= Duration::from_millis(10));
        assert!(!end.is_cleanup_over());
    }

    #[test]
    fn a_wait_can_have_a_time_of_its_own() {
        let end = RunEnd::new();
        let soon = Some(Instant::now() + Duration::from_millis(5));
        assert_eq!(
            end.wait_until(soon, pending::<()>()),
            Err(NotDone::TimeIsUp)
        );
        assert_eq!(end.wait_until(soon, async { 1 }), Ok(1));
        assert!(!end.has_told_script());
    }
}
