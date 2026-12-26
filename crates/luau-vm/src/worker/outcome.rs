//! How the run of a script went, for its host. There is one for each run, which all of its workers share, those that its workers start included.
//! It does not say when to stop: that is for [`RunEnd`].

use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use crate::{copied::Failure, run_end::RunEnd, vm::Error};

pub(crate) struct Outcome {
    /// Of the script. All of its workers end with it.
    end_of_script: RunEnd,
    /// Whether a coroutine that is not a part of the script did not catch an error. The script goes on, but has failed when it ends.
    has_failed_task: AtomicBool,
    /// The first error that ended a worker. It ends the script.
    worker_failure: OnceLock<Arc<Failure>>,
}

impl Outcome {
    pub fn new(end_of_script: RunEnd) -> Self {
        Self {
            end_of_script,
            has_failed_task: AtomicBool::new(false),
            worker_failure: OnceLock::new(),
        }
    }

    pub fn end_of_script(&self) -> &RunEnd {
        &self.end_of_script
    }

    pub fn task_failed(&self) {
        self.has_failed_task.store(true, Ordering::Relaxed);
    }

    /// Ends the script. Call this before a caller of the worker hears of it, so that a script that ends then has failed too.
    pub fn worker_failed(&self, failure: Arc<Failure>) {
        // In this order, whoever sees the end finds the reason.
        if self.worker_failure.set(failure).is_ok() {
            self.end_of_script.end();
        }
    }

    /// The first error that ended a worker, if one has.
    pub fn worker_failure(&self) -> Option<&Arc<Failure>> {
        self.worker_failure.get()
    }

    /// For a script that has ended without an error of its own.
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
