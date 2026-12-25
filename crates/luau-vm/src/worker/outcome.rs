//! What a script and all of its workers have to say about how its run went. There is one for each run, which those that its workers start share too.

use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::Notify;

use crate::vm::Error;

#[derive(Default)]
pub(crate) struct Outcome {
    /// Whether a coroutine that is not a part of the script did not catch an error. The script goes on, but has failed when it ends.
    has_failed_task: AtomicBool,
    /// The first error that ended a worker. It ends the script.
    worker_error: OnceLock<Error>,
    /// Wakes the script for that.
    wake: Notify,
}

impl Outcome {
    pub fn task_failed(&self) {
        self.has_failed_task.store(true, Ordering::Relaxed);
    }

    /// Call this before a caller of the worker hears of it, so that a script that ends then has failed too. It ends only once the worker has
    /// [woken](Self::wake) it.
    pub fn worker_failed(&self, error: &Error) {
        let _ = self.worker_error.set(error.clone());
    }

    /// For the end of a worker.
    pub fn wake(&self) {
        self.wake.notify_one();
    }

    /// Waits for the error of a worker. Only the script does.
    pub async fn worker_error(&self) -> Error {
        loop {
            if let Some(error) = self.worker_error.get() {
                return error.clone();
            }
            self.wake.notified().await;
        }
    }

    /// For the end of the script.
    pub fn result(&self) -> Result<(), Error> {
        if let Some(error) = self.worker_error.get() {
            return Err(error.clone());
        }
        if self.has_failed_task.load(Ordering::Relaxed) {
            return Err("a task of the script failed".into());
        }
        Ok(())
    }
}
