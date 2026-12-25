//! What a script and all of its workers have to say about how its run went. There is one for each run, which those that its workers start share too.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use luau_sys::lua_State;

use super::stop::{MUST_END, Stop};
use crate::{copied::Failure, vm::Error};

#[derive(Default)]
pub(crate) struct Outcome {
    /// Whether a coroutine that is not a part of the script did not catch an error. The script goes on, but has failed when it ends.
    has_failed_task: AtomicBool,
    /// The first error that ended a worker. It ends the script.
    worker_failure: OnceLock<Arc<Failure>>,
    /// Ends the script for that, wherever it is and whatever it catches.
    script_stop: Stop,
}

impl Outcome {
    pub fn task_failed(&self) {
        self.has_failed_task.store(true, Ordering::Relaxed);
    }

    /// Ends the script. Call this before a caller of the worker hears of it, so that a script that ends then has failed too.
    pub fn worker_failed(&self, failure: Arc<Failure>) {
        if self.worker_failure.set(failure).is_ok() {
            self.script_stop.stop();
        }
    }

    /// The first error that ended a worker, if one has.
    pub fn worker_failure(&self) -> Option<&Arc<Failure>> {
        self.worker_failure.get()
    }

    /// Waits for the first error that ends a worker. Only the script does.
    pub async fn wait_for_worker_failure(&self) -> Error {
        self.script_stop.stopped().await;
        // There always is one, because `worker_failed` sets it first.
        self.worker_failure()
            .map_or_else(|| MUST_END.into(), |failure| failure.to_string())
    }

    /// Lets the error of a worker end the script of this VM.
    ///
    /// # Safety
    /// `l` must belong to the open VM of the script. Call [`finish_run`](Self::finish_run) when that has ended.
    pub unsafe fn attach(&self, l: *mut lua_State) {
        // SAFETY: as above.
        unsafe { self.script_stop.attach(l) };
    }

    /// The script has its error, or has ended. A worker can still fail after that, but has nothing to end any more: not what shows the error, and not the
    /// next script.
    pub fn finish_run(&self) {
        self.script_stop.detach();
    }

    /// For the end of the script.
    pub fn result(&self) -> Result<(), Error> {
        if let Some(failure) = self.worker_failure() {
            return Err(failure.to_string());
        }
        if self.has_failed_task.load(Ordering::Relaxed) {
            return Err("a task of the script failed".into());
        }
        Ok(())
    }
}
