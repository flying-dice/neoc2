//! What a script has together with all of its workers, and theirs: how many there can be, how much memory their copies can have, and who is still
//! there. It belongs to the VM of the script and outlives each run, because a worker can too.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use tokio::sync::Notify;

use crate::{
    budget::Budget,
    run_end::{NotDone, Reason, RunEnd, block_on},
};

/// What a script and all of its workers can have together, those that its workers start included. See
/// [`Vm::add_workers`](crate::Vm::add_workers).
///
/// The limits of a VM are apart from these: each worker has those that its own VM got with [`Vm::limit`](crate::Vm::limit).
/// Neither says how much memory the process needs: a native library can allocate what it likes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerLimits {
    /// How many workers there can be at once. One counts until its thread has ended, also after the script has.
    pub workers: usize,
    /// How many bytes all that is on its way between VMs can have: arguments, results, errors, and for a new worker the path of its module, the
    /// names of its functions and the name of the script, which it keeps. They count from before they are copied until the other VM has them.
    pub copied_bytes: usize,
}

impl Default for WorkerLimits {
    /// 256 workers and 1 GiB.
    fn default() -> Self {
        Self {
            workers: 256,
            copied_bytes: 1 << 30,
        }
    }
}

pub(crate) struct Scope {
    pub copy_budget: Arc<Budget>,
    registry: Mutex<Registry>,
    /// Told when a worker leaves the registry.
    has_changed: Notify,
}

struct Registry {
    max_workers: usize,
    /// Those whose thread has not ended, by a number that no other has.
    workers: BTreeMap<u64, RunEnd>,
    last_id: u64,
}

#[derive(Debug, PartialEq)]
pub(super) enum Refused {
    /// Who asks has been stopped itself.
    Stopped,
    TooMany,
}

impl Scope {
    pub fn new(limits: WorkerLimits) -> Arc<Self> {
        Arc::new(Self {
            copy_budget: Budget::new(limits.copied_bytes),
            registry: Mutex::new(Registry {
                max_workers: limits.workers,
                workers: BTreeMap::new(),
                last_id: 0,
            }),
            has_changed: Notify::new(),
        })
    }

    /// For what is new from now on. All that is there still counts.
    pub fn set_limits(&self, limits: WorkerLimits) {
        self.copy_budget.set_limit(limits.copied_bytes);
        self.lock().max_workers = limits.workers;
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a place for a worker, for what waits for its thread to keep. The run of the worker is below that of whoever starts it.
    pub(super) fn admit(self: &Arc<Self>, starter: &RunEnd) -> Result<Slot, Refused> {
        let end = starter.below();
        if end.is_over() {
            return Err(Refused::Stopped);
        }
        let mut registry = self.lock();
        if registry.workers.len() >= registry.max_workers {
            return Err(Refused::TooMany);
        }
        registry.last_id += 1;
        let id = registry.last_id;
        registry.workers.insert(id, end.clone());
        drop(registry);
        Ok(Slot {
            scope: self.clone(),
            id,
            end,
        })
    }

    pub(super) fn max_workers(&self) -> usize {
        self.lock().max_workers
    }

    /// How many have not ended.
    pub fn count(&self) -> usize {
        self.lock().workers.len()
    }

    /// Waits until all workers have ended whose run is this one or below it. This one must be over. Each has the time for its cleanup from its own end
    /// on, but no more than this one. If this is for a script that goes on, the wait ends with that.
    pub fn wait_for_cleanup(&self, end: &RunEnd, script: Option<&RunEnd>) {
        loop {
            // It also hears of a change that comes between the look and the wait.
            let has_changed = self.has_changed.notified();
            let Some(last) = self.last_cleanup_within(end) else {
                return;
            };
            if let Some(script) = script {
                if script.wait_until(Some(last), has_changed) == Err(NotDone::RunIsOver) {
                    return;
                }
            } else {
                block_on(Some(last), has_changed);
            }
        }
    }

    /// Until when to wait for those that are still there. Nothing if there is no reason to wait.
    fn last_cleanup_within(&self, end: &RunEnd) -> Option<Instant> {
        let last_of_all = end.end_of_cleanup()?;
        let registry = self.lock();
        let workers = registry.workers.values();
        let within = workers.filter(|worker| worker.is_within(end));
        // One below can end a moment later than what is above it, and has no more time for that.
        let times = within.map(|worker| {
            worker
                .end_of_cleanup()
                .map_or(last_of_all, |last| last.min(last_of_all))
        });
        times.filter(|last| *last > Instant::now()).max()
    }

    /// Waits until there is room for another worker. Fails if there is none after this time, or if the run ends before.
    pub(super) fn wait_for_room(&self, end: &RunEnd, time: Duration) -> Result<(), NotDone> {
        let has_room = self.wait_until(|registry| registry.workers.len() < registry.max_workers);
        end.wait_until(Some(Instant::now() + time), has_room)
    }

    /// For the host, after the script. Returns whether all have ended in this time.
    pub fn wait_for_all(&self, time: Duration) -> bool {
        // Nothing if that is later than a clock can tell.
        let last = Instant::now().checked_add(time);
        block_on(
            last,
            self.wait_until(|registry| registry.workers.is_empty()),
        )
        .is_some()
    }

    async fn wait_until(&self, is_done: impl Fn(&Registry) -> bool) {
        loop {
            // It also hears of a change that comes between the look and the wait.
            let has_changed = self.has_changed.notified();
            if is_done(&self.lock()) {
                return;
            }
            has_changed.await;
        }
    }
}

/// The place of a worker, which the scope gets back when this is dropped. So keep it until the thread of the worker has ended, however long the
/// script has been over.
pub(super) struct Slot {
    scope: Arc<Scope>,
    id: u64,
    pub end: RunEnd,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Those that it has started have nobody left to work for.
        self.end.end_for(Reason::Finished);
        self.scope.lock().workers.remove(&self.id);
        self.scope.has_changed.notify_waiters();
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    fn scope(workers: usize) -> Arc<Scope> {
        Scope::new(WorkerLimits {
            workers,
            ..WorkerLimits::default()
        })
    }

    /// `neoc` has these, and its feature names them.
    #[test]
    fn without_other_limits_there_can_be_256_workers() {
        let limits = WorkerLimits::default();
        assert_eq!((limits.workers, limits.copied_bytes), (256, 1 << 30));
    }

    #[test]
    fn a_worker_counts_until_its_slot_is_dropped() {
        let scope = scope(1);
        let script = RunEnd::new();
        let slot = scope.admit(&script).unwrap();
        script.end();
        let next = RunEnd::new();
        assert_eq!(scope.admit(&next).err(), Some(Refused::TooMany));
        assert!(!scope.wait_for_all(Duration::ZERO));
        drop(slot);
        assert!(scope.wait_for_all(Duration::ZERO));
        assert!(scope.admit(&next).is_ok());
    }

    #[test]
    fn new_limits_keep_what_is_there() {
        let scope = scope(1);
        let script = RunEnd::new();
        let slot = scope.admit(&script).unwrap();
        scope.set_limits(WorkerLimits {
            workers: 2,
            copied_bytes: 0,
        });
        assert_eq!(scope.count(), 1);
        let _second = scope.admit(&script).unwrap();
        assert_eq!(scope.admit(&script).err(), Some(Refused::TooMany));
        drop(slot);
        assert_eq!(scope.count(), 1);
    }

    #[test]
    fn a_wait_is_for_those_below_and_no_others() {
        let scope = scope(4);
        let script = RunEnd::new();
        let _other = scope.admit(&script).unwrap();
        let slot = scope.admit(&script).unwrap();
        let end = slot.end.clone();
        let between = scope.admit(&end).unwrap();
        let below = scope.admit(&between.end).unwrap();
        end.end();
        // The one below is still found without these.
        drop((slot, between));
        assert_eq!(scope.last_cleanup_within(&end), end.end_of_cleanup());
        thread::scope(|threads| {
            threads.spawn(|| {
                thread::sleep(Duration::from_millis(10));
                drop(below);
            });
            // The end of what it waits for does not cut it short.
            scope.wait_for_cleanup(&end, Some(&script));
            assert_eq!(scope.count(), 1);
        });
        assert_eq!(scope.last_cleanup_within(&end), None);
    }

    /// Otherwise one that nothing can stop would hold up the end for longer than 5 seconds after its own.
    #[test]
    fn a_worker_that_ended_before_its_script_has_no_more_time_than_others() {
        let scope = scope(4);
        let script = RunEnd::new();
        let first = scope.admit(&script).unwrap();
        first.end.end();
        thread::sleep(Duration::from_millis(2));
        let second = scope.admit(&script).unwrap();
        script.end();
        assert_eq!(scope.last_cleanup_within(&script), script.end_of_cleanup());
        drop(second);
        let last = scope.last_cleanup_within(&script);
        assert_eq!(last, first.end.end_of_cleanup());
        assert!(last < script.end_of_cleanup());
    }

    #[test]
    fn what_is_over_starts_nothing_more() {
        let scope = scope(10);
        let script = RunEnd::new();
        let parent = scope.admit(&script).unwrap();
        let child = scope.admit(&parent.end).unwrap();
        let end = parent.end.clone();
        drop(parent);
        assert!(child.end.is_over() && !script.is_over());
        assert_eq!(scope.admit(&child.end).err(), Some(Refused::Stopped));
        assert_eq!(scope.admit(&end).err(), Some(Refused::Stopped));
    }
}
