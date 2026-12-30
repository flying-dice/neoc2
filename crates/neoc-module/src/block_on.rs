//! Lets a function that can ask wait for an `async` one.

use std::{
    future::{Future, poll_fn},
    io, panic,
    pin::pin,
    sync::{Mutex, OnceLock, PoisonError},
    task::Poll,
    time::Duration,
};

use tokio::{
    runtime::{Builder, Runtime},
    time::{self, MissedTickBehavior},
};

use crate::Waiting;

/// How long a future goes on at most after nobody waits, while it waits for something.
const CHECK: Duration = Duration::from_millis(50);

/// Waits for a future on this thread, and drops it once nobody waits for the call any more. This is how a function that
/// [`Module::function_that_can_ask`](crate::Module::function_that_can_ask) takes calls an `async fn`. With the feature `async`.
///
/// ```
/// use neoc_module::{Module, Waiting, block_on};
///
/// async fn later(text: &str) -> String {
///     text.to_owned()
/// }
///
/// fn shout(waiting: &Waiting, text: &str) -> String {
///     block_on(waiting, later(text)).to_uppercase()
/// }
///
/// Module::new().function_that_can_ask("shout", shout);
/// ```
///
/// The future can borrow the arguments, and need not be `Send`, as this thread makes and polls it. What `module-bindgen` writes
/// only calls an `async fn` with a future that is `Send` though, because `neoc` calls it on another thread than the script's: one
/// that is not can use what belongs to that thread. All calls of a library share one `tokio` runtime, which has a thread
/// of its own for what the futures wait for, so that what one opens works in the next.
///
/// An author whose `async fn` uses state of its thread, such as a `thread_local!`, has it hold a value of an own type across an
/// `await`, with a `PhantomData<*const ()>` in it and an empty `Drop`. The future is then not `Send`, and `module-bindgen` leaves the
/// function out. It cannot find such state itself: a function that uses it and has a `Send` future does not find there what the
/// thread of the script has.
///
/// Once nobody waits, this does not return: it unwinds as a panic does, but without the message of one, and `neoc` discards
/// what comes of it. Limits:
///
/// - A future that blocks its thread without an `await` is not interrupted.
/// - Tasks that the crate has spawned itself go on.
/// - A script that only closes the coroutine does not cancel the call, because `neoc` still waits for it.
///
/// Also unwinds, with what the system said, if the runtime cannot be started. The script then gets that as an error, and a later call
/// tries again.
pub fn block_on<F: Future>(waiting: &Waiting, future: F) -> F::Output {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    let runtime = started(&RUNTIME, &STARTING, || {
        Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("async")
            .enable_all()
            .build()
    });
    let runtime = match runtime {
        Ok(runtime) => runtime,
        Err(error) => panic::resume_unwind(Box::new(error.to_string())),
    };
    let output = runtime.handle().block_on(async move {
        // In here, so that it is dropped inside of the runtime too.
        let mut future = pin!(future);
        let mut checks = time::interval(CHECK);
        checks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        poll_fn(|context| {
            while !waiting.is_over() {
                // Only a tick that is still to come wakes this again.
                if checks.poll_tick(context).is_pending() {
                    return future.as_mut().poll(context).map(Some);
                }
            }
            Poll::Ready(None)
        })
        .await
    });
    output.unwrap_or_else(|| panic::resume_unwind(Box::new("nobody waits any more".to_owned())))
}

/// What `kept` has, or else what `start` makes, one caller at a time. Only a success is kept, so that a later call tries again.
fn started<'a, T>(
    kept: &'a OnceLock<T>,
    starting: &Mutex<()>,
    start: impl FnOnce() -> io::Result<T>,
) -> io::Result<&'a T> {
    if let Some(started) = kept.get() {
        return Ok(started);
    }
    // It guards no value, so a panic of another caller has broken nothing.
    let _starting = starting.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(started) = kept.get() {
        return Ok(started);
    }
    let started = start()?;
    Ok(kept.get_or_init(|| started))
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        future::pending,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
        sync::atomic::{AtomicU32, Ordering},
        thread,
    };

    use tokio::runtime::Handle;

    use super::*;
    use crate::{interface, message_of_panic};

    fn waiting(is_over: u32) -> Waiting {
        Waiting(interface::Waiting {
            is_over: AtomicU32::new(is_over),
        })
    }

    /// Counts when it is dropped, and whether that was inside of a runtime.
    struct Dropped<'a>(&'a Cell<u32>);

    impl Drop for Dropped<'_> {
        fn drop(&mut self) {
            assert!(Handle::try_current().is_ok());
            self.0.set(self.0.get() + 1);
        }
    }

    /// What `block_on` unwinds with, for a future that would go on for ever.
    fn given_up(waiting: &Waiting, dropped: &Cell<u32>, polled: &Cell<bool>) -> String {
        let guard = Dropped(dropped);
        let run = || {
            block_on(waiting, async move {
                let _guard = guard;
                polled.set(true);
                pending::<()>().await;
            });
        };
        message_of_panic(catch_unwind(AssertUnwindSafe(run)).unwrap_err())
    }

    #[test]
    fn only_a_start_that_succeeds_is_kept() {
        let (kept, starting) = (OnceLock::new(), Mutex::new(()));
        let failed = started(&kept, &starting, || Err(io::Error::other("no threads")));
        assert_eq!(
            failed.map_err(|error| error.to_string()),
            Err("no threads".to_owned())
        );
        assert_eq!(*started(&kept, &starting, || Ok(1)).unwrap(), 1);
        let again = started(&kept, &starting, || panic!("it has started"));
        assert_eq!(*again.unwrap(), 1);
    }

    #[test]
    fn a_future_can_borrow_and_need_not_be_send() {
        let text = String::from("pear");
        let borrowed = block_on(&waiting(0), async {
            let shared = Rc::new(text.as_str());
            time::sleep(Duration::from_millis(1)).await;
            *shared
        });
        assert_eq!(borrowed, "pear");
    }

    #[test]
    fn all_calls_have_one_runtime() {
        let id = || block_on(&waiting(0), async { Handle::current().id() });
        let other = thread::spawn(id).join().unwrap();
        assert_eq!(id(), other);
    }

    #[test]
    fn a_future_is_not_started_if_nobody_waits() {
        let (dropped, polled) = (Cell::new(0), Cell::new(false));
        let message = given_up(&waiting(1), &dropped, &polled);
        assert_eq!(message, "nobody waits any more");
        assert_eq!((dropped.get(), polled.get()), (1, false));
    }

    #[test]
    fn a_future_is_dropped_once_nobody_waits() {
        let waiting = waiting(0);
        let (dropped, polled) = (Cell::new(0), Cell::new(false));
        thread::scope(|threads| {
            threads.spawn(|| {
                thread::sleep(Duration::from_millis(20));
                waiting.0.is_over.store(1, Ordering::Release);
            });
            let message = given_up(&waiting, &dropped, &polled);
            assert_eq!(message, "nobody waits any more");
        });
        assert_eq!(dropped.get(), 1);
    }
}
