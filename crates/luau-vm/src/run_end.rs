//! The end of a run: when it comes, why, and the ways to wait for something until then.
//!
//! A run is over once, for the first reason that comes up. Whatever holds up a script waits with a function of [`RunEnd`], and so ends with the run,
//! at once: nothing asks a clock again and again. Whoever looks whether a run is over also compares the time of the script, because the
//! watchdog can come a moment later. What such a wait brings can only be used if the run is not over. Who ends whom is in `scope.rs`.
//!
//! Luau looks for the end at each call, return and turn of a loop. It does not when it resumes a coroutine, whose first or next step can be a
//! function of Rust. So [`raise_if_over`] is in front of all that the loop, a task or a cleanup resumes, and `print` and each finalizer look too.
//! What is left are functions of Rust that Luau's own code calls, such as a metamethod or what `table.sort` got. They can run until the next call,
//! return or turn of a loop.
//!
//! `clippy.toml` refuses the ways of the standard library to wait. These can hold up a script too, and no lint sees them:
//! - A function of Rust that blocks. Nothing ends it. The end of a run waits for 5 seconds for the threads of its workers.
//! - A question at the terminal of `neoc`, which only its answer ends, and `print` meanwhile: the question holds the lock of C that it waits for.
//! - Any output, after somebody has stopped the terminal with Ctrl+S. Only they can let it go on.
//! - Luau's compiler, and functions of Luau that take long. These end by themselves.
//! - The script in a `.config.luau`. It has a VM and 2 seconds of its own.
//! - The thread that joins that of a worker. It can wait for ever, but nobody waits for it for longer than that.

use std::{
    ffi::c_int,
    future::poll_fn,
    io,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering, fence},
    },
    task::{Context, Poll, Wake},
    thread::{self, Thread},
    time::{Duration, Instant},
};

use luau_sys::*;
use tokio::task::unconstrained;

use crate::{
    limits::{self, interrupt_of},
    state::raise,
    scope::{Reason, RunEnd},
    tasks::with_tasks,
    watchdog::Alarm,
};

/// Why something that a script waited for did not come.
#[derive(Debug, PartialEq)]
pub(crate) enum NotDone {
    TimeIsUp,
    RunIsOver,
}

/// At most an error handler of the script sees it, before the end stops that too. Its host gets the reason.
pub(crate) const MUST_END: &str = "the script must end";

impl RunEnd {
    /// Has the watchdog end the script when its time is up, unless what this returns is dropped before. Whoever looks whether the run is over finds
    /// that anyway.
    pub fn watch_deadline(&self) -> io::Result<Option<Alarm>> {
        let deadline = self.deadline().filter(|_| self.is_script());
        deadline.map(|at| Alarm::new(at, self.clone())).transpose()
    }

    /// The result of this, or nothing if the run is over first.
    pub async fn unless_over<T>(&self, result: impl Future<Output = T>) -> Option<T> {
        let (mut over, mut result) = (pin!(self.over()), pin!(result));
        poll_fn(|context| {
            if over.as_mut().poll(context).is_ready() {
                return Poll::Ready(None);
            }
            let result = result.as_mut().poll(context);
            // It can have ended the run itself, or taken long.
            result.map(|result| (!self.is_over()).then_some(result))
        })
        .await
    }

    /// What the script has waited for in another way, or nothing if the run is over by now. The script then has to get an error.
    /// At most an error handler of it sees that.
    pub fn accept<T>(&self, result: T) -> Option<T> {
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
    pub fn wait_until<T>(
        &self,
        last: Option<Instant>,
        result: impl Future<Output = T>,
    ) -> Result<T, NotDone> {
        let result = block_on(last, self.unless_over(result)).ok_or(NotDone::TimeIsUp)?;
        self.accept(result).flatten().ok_or(NotDone::RunIsOver)
    }
}

/// Holds up this thread until this has a result, or until this time. For a script, use [`RunEnd::wait`].
#[expect(clippy::disallowed_methods, reason = "all others wait with this")]
pub(crate) fn block_on<T>(last: Option<Instant>, result: impl Future<Output = T>) -> Option<T> {
    struct Unpark {
        thread: Thread,
        /// Anything else on this thread can take the one permit of `park`, so that does not tell.
        is_woken: AtomicBool,
    }

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.is_woken.store(true, Ordering::Release);
            self.thread.unpark();
        }
    }

    let unpark = Arc::new(Unpark {
        thread: thread::current(),
        is_woken: AtomicBool::new(false),
    });
    let waker = unpark.clone().into();
    let mut context = Context::from_waker(&waker);
    // In a task of tokio, its channels stop giving results after a while, until the task lets others run. This never does.
    let mut result = pin!(unconstrained(result));
    loop {
        if let Poll::Ready(result) = result.as_mut().poll(&mut context) {
            return Some(result);
        }
        loop {
            // Also if it was woken, because something can do that each time.
            let time_left = last.map(|last| last.saturating_duration_since(Instant::now()));
            if time_left == Some(Duration::ZERO) {
                return None;
            }
            if unpark.is_woken.swap(false, Ordering::Acquire) {
                break;
            }
            match time_left {
                Some(time_left) => thread::park_timeout(time_left),
                None => thread::park(),
            }
        }
    }
}

/// [`raise_end`], as Luau holds it. Nothing takes its place until the script has ended.
pub(crate) const RAISE_END: *mut () = raise_end as *mut ();

/// Once this is set, Luau raises an error wherever the script is, and again if it catches that. `phase` is as for the one in `limits.rs`.
unsafe extern "C-unwind" fn raise_end(l: *mut lua_State, phase: c_int) {
    // SAFETY: Luau calls this in a call of the script, or in a step of a collection, where an error must not come.
    unsafe {
        if phase >= 0 {
            limits::at_collection_step(l, phase);
            return;
        }
        raise_at_end(l, l);
    }
}

/// Whether Luau raises an error for the end of the run at the next call, return or turn of a loop.
///
/// # Safety
/// `l` must belong to an open VM.
pub(crate) unsafe fn is_end_noticed(l: *mut lua_State) -> bool {
    // SAFETY: as above.
    unsafe { interrupt_of(l) }.load(Ordering::Relaxed) == RAISE_END
}

/// Raises the same error if the run is over. Call it before Rust has a coroutine go on, which gets its line named if a limit ended the run.
///
/// # Safety
/// `l` must be running a call in a VM with tasks, and the coroutine must be alive.
pub(crate) unsafe fn raise_if_over(l: *mut lua_State, coroutine: *mut lua_State) {
    // SAFETY: as above. This only looks at one field, because it is in front of each turn.
    unsafe {
        if is_end_noticed(l) {
            raise_at_end(l, coroutine);
        }
    }
}

/// # Safety
/// As for [`raise_if_over`], and the run must be over.
unsafe fn raise_at_end(l: *mut lua_State, coroutine: *mut lua_State) -> ! {
    // Who called this has read the field without an order. With this, the reason is visible here too.
    fence(Ordering::Acquire);
    // SAFETY: as above.
    unsafe {
        let is_limit = with_tasks(l, |tasks| {
            let end = tasks.end();
            end.tell_script();
            end.reason() == Some(Reason::Limit)
        });
        if is_limit {
            limits::raise_for_limit(l, coroutine);
        }
        lua_rawcheckstack(l, 2);
        raise(l, MUST_END)
    }
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use super::*;
    use crate::scope::{Scope, WorkerLimits, tests::script};

    #[test]
    fn a_wait_ends_with_the_run() {
        let stopped = script();
        let scope = Scope::new(WorkerLimits::default());
        let above = scope.start_script(None);
        let worker = scope.admit(&above.end).unwrap();
        let soon = Instant::now() + Duration::from_millis(20);
        let timed = Scope::new(WorkerLimits::default()).start_script(Some(soon));
        let _alarm = timed.end.watch_deadline().unwrap();
        thread::scope(|scope| {
            let waits = [&stopped, &worker, &timed]
                .map(|slot| scope.spawn(|| slot.end.wait(pending::<()>())));
            thread::sleep(Duration::from_millis(10));
            stopped.end.end_for(Reason::Stopped);
            above.end.end_for(Reason::Finished);
            for wait in waits {
                assert_eq!(wait.join().unwrap(), None);
            }
        });
        assert!(stopped.end.has_told_script() && timed.end.has_told_script());
        // Nothing starts after it either, and what has come by then is of no use.
        assert_eq!(stopped.end.wait(async { 1 }), None);
        assert_eq!(stopped.end.accept(1), None);
    }

    #[test]
    fn a_result_that_ends_the_run_does_not_count() {
        let end = &script().end;
        let result = end.unless_over(async {
            end.end_for(Reason::Stopped);
            1
        });
        assert_eq!(block_on(None, result), Some(None));
    }

    /// Otherwise this would wait for ever.
    #[test]
    fn a_wait_hears_of_the_end_whatever_else_parks_its_thread() {
        let end = &script().end;
        let result = end.wait(poll_fn(|_| {
            end.end_for(Reason::Stopped);
            thread::park_timeout(Duration::ZERO);
            Poll::<()>::Pending
        }));
        assert_eq!(result, None);
    }

    #[test]
    fn a_wait_ends_in_time_whatever_wakes_it() {
        let restless = poll_fn(|context| {
            context.waker().wake_by_ref();
            Poll::<()>::Pending
        });
        let soon = Some(Instant::now() + Duration::from_millis(5));
        assert_eq!(block_on(soon, restless), None);
    }

    /// Tokio gives a task 128 results of channels before it has to let others run.
    #[test]
    fn a_task_of_tokio_can_wait_as_often_as_it_likes() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let script = script();
        let soon = || Some(Instant::now() + Duration::from_secs(5));
        runtime.block_on(async {
            for number in 0..300 {
                let (sender, receiver) = tokio::sync::oneshot::channel();
                sender.send(number).unwrap();
                assert_eq!(script.end.wait_until(soon(), receiver), Ok(Ok(number)));
            }
        });
    }

    #[test]
    fn a_wait_can_have_a_time_of_its_own() {
        let end = &script().end;
        let soon = Some(Instant::now() + Duration::from_millis(5));
        assert_eq!(
            end.wait_until(soon, pending::<()>()),
            Err(NotDone::TimeIsUp)
        );
        assert_eq!(end.wait_until(soon, async { 1 }), Ok(1));
        assert!(!end.has_told_script());
    }
}
