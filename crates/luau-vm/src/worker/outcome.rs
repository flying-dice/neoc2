//! What a script and all of its workers have to say about how its run went. There is one for each run, which those that its workers start share too.

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::Notify;

use crate::{copied::Failure, vm::Error};

#[derive(Default)]
pub(crate) struct Outcome {
    /// Whether a coroutine that is not a part of the script did not catch an error. The script goes on, but has failed when it ends.
    has_failed_task: AtomicBool,
    /// The first error that ended a worker. It ends the script.
    worker_failure: OnceLock<Arc<Failure>>,
    /// Wakes the script for that.
    wake: Notify,
}

impl Outcome {
    pub fn task_failed(&self) {
        self.has_failed_task.store(true, Ordering::Relaxed);
    }

    /// Ends the script, as soon as that waits. Call this before a caller of the worker hears of it, so that a script that ends then has failed too.
    pub fn worker_failed(&self, failure: Arc<Failure>) {
        if self.worker_failure.set(failure).is_ok() {
            self.wake.notify_one();
        }
    }

    pub fn worker_failure(&self) -> Option<&Arc<Failure>> {
        self.worker_failure.get()
    }

    /// Waits for that. Only the script does.
    pub async fn worker_error(&self) -> Error {
        loop {
            if let Some(failure) = self.worker_failure() {
                return failure.to_string();
            }
            self.wake.notified().await;
        }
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
