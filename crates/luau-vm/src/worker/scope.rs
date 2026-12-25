//! What a script has together with all of its workers, and theirs: how many there can be, how much memory their copies can have, and who is still
//! there. It belongs to the VM of the script and outlives each run, because a worker can too.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use super::stop::Stop;
use crate::budget::Budget;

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

/// How long a script waits at its end for workers that it has stopped. Luau code ends at once. But nothing can stop a function of Rust that
/// blocks, such as one that sleeps or reads. The thread of that ends when it returns, or with the program.
pub(super) const LONGEST_END: Duration = Duration::from_secs(5);

/// How often what holds up the script looks whether that must end.
pub(super) const LOOK_AGAIN: Duration = Duration::from_millis(20);

pub(crate) struct Scope {
    pub copy_budget: Arc<Budget>,
    registry: Mutex<Registry>,
    /// Told when a worker leaves the registry, or is left behind.
    has_changed: Condvar,
}

/// No two workers of a scope have the same.
pub(crate) type WorkerId = u64;

struct Registry {
    max_workers: usize,
    workers: BTreeMap<WorkerId, Registered>,
    last_id: WorkerId,
}

struct Registered {
    /// The worker that started it. Nothing if the script did.
    parent: Option<WorkerId>,
    stop: Arc<Stop>,
    /// Somebody has waited for it in vain: a script at its end, or one that could not start it. Nobody does again.
    is_left_behind: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum Refused {
    /// Who asks has been stopped itself.
    Stopped,
    TooMany,
}

impl Registry {
    /// Those that this has started, and that these have.
    fn below(&self, parent: WorkerId) -> BTreeSet<WorkerId> {
        let mut found = BTreeSet::new();
        // Each comes after the one that has started it.
        for (id, worker) in &self.workers {
            if worker
                .parent
                .is_some_and(|other| other == parent || found.contains(&other))
            {
                found.insert(*id);
            }
        }
        found
    }

    /// Waits for nothing.
    fn stop(&self, ids: &BTreeSet<WorkerId>) {
        for worker in ids.iter().filter_map(|id| self.workers.get(id)) {
            worker.stop.stop();
        }
    }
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
            has_changed: Condvar::new(),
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

    /// Makes a place for a worker, for what waits for its thread to keep. The registry is locked for this and for each stop, so none is missed.
    pub(super) fn admit(self: &Arc<Self>, parent: Option<WorkerId>) -> Result<Slot, Refused> {
        let mut registry = self.lock();
        let is_stopped = parent.is_some_and(|parent| {
            let parent = registry.workers.get(&parent);
            parent.is_none_or(|parent| parent.stop.is_stopped())
        });
        if is_stopped {
            return Err(Refused::Stopped);
        }
        if registry.workers.len() >= registry.max_workers {
            return Err(Refused::TooMany);
        }
        registry.last_id += 1;
        let id = registry.last_id;
        let stop = Arc::<Stop>::default();
        registry.workers.insert(
            id,
            Registered {
                parent,
                stop: stop.clone(),
                is_left_behind: false,
            },
        );
        Ok(Slot(Member {
            scope: self.clone(),
            id,
            stop,
        }))
    }

    /// Stops this worker and those below it, whatever they are doing. Returns all of them.
    pub(super) fn stop(&self, id: WorkerId) -> BTreeSet<WorkerId> {
        let registry = self.lock();
        let mut stopped = registry.below(id);
        stopped.insert(id);
        registry.stop(&stopped);
        stopped
    }

    fn stop_all(&self) {
        for worker in self.lock().workers.values() {
            worker.stop.stop();
        }
    }

    pub(super) fn stop_below(&self, id: WorkerId) {
        let registry = self.lock();
        registry.stop(&registry.below(id));
    }

    pub(super) fn max_workers(&self) -> usize {
        self.lock().max_workers
    }

    /// How many have not ended.
    pub fn count(&self) -> usize {
        self.lock().workers.len()
    }

    /// Stops all, for the end of the script, and waits for them, but not longer than [`LONGEST_END`].
    pub fn end(&self) {
        self.stop_all();
        self.wait_at_end(LONGEST_END);
    }

    /// Waits for these to end, but not for those that somebody has waited for in vain before. If some have not in this time, nobody waits for them
    /// again. Gives up once `must_end` says yes, and leaves them to [`Self::end`], which waits for all together.
    pub(super) fn wait_for(
        &self,
        ids: &BTreeSet<WorkerId>,
        time: Duration,
        must_end: impl Fn() -> bool,
    ) {
        let last = Instant::now() + time;
        while !must_end() {
            let time_left = last.saturating_duration_since(Instant::now());
            let is_last = time_left <= LOOK_AGAIN;
            if self.wait_until_ended(time_left.min(LOOK_AGAIN), |id| ids.contains(&id)) {
                return;
            }
            if is_last {
                self.leave_behind(|id| ids.contains(&id));
                return;
            }
        }
    }

    /// Waits until there is room for another worker, or until this time is over.
    pub(super) fn wait_for_room(&self, time: Duration) {
        self.wait_while(time, |registry| {
            registry.workers.len() >= registry.max_workers
        });
    }

    pub fn wait_for_all(&self, time: Duration) -> bool {
        self.wait_while(time, |registry| !registry.workers.is_empty())
    }

    /// Waits this long for all that are not left behind, and then leaves the rest behind.
    fn wait_at_end(&self, time: Duration) {
        if !self.wait_until_ended(time, |_| true) {
            self.leave_behind(|_| true);
        }
    }

    /// Waits this long for those that are meant and not left behind. Returns whether all of them have ended.
    fn wait_until_ended(&self, time: Duration, is_meant: impl Fn(WorkerId) -> bool) -> bool {
        self.wait_while(time, |registry| {
            let mut workers = registry.workers.iter();
            workers.any(|(id, worker)| is_meant(*id) && !worker.is_left_behind)
        })
    }

    fn leave_behind(&self, is_meant: impl Fn(WorkerId) -> bool) {
        for (id, worker) in &mut self.lock().workers {
            worker.is_left_behind |= is_meant(*id);
        }
        self.has_changed.notify_all();
    }

    fn wait_while(&self, time: Duration, must_wait: impl Fn(&Registry) -> bool) -> bool {
        // Nothing if that is later than a clock can tell.
        let last = Instant::now().checked_add(time);
        let mut registry = self.lock();
        while must_wait(&registry) {
            let time_left = last.map_or(Duration::MAX, |last| {
                last.saturating_duration_since(Instant::now())
            });
            if time_left.is_zero() {
                return false;
            }
            registry = self
                .has_changed
                .wait_timeout(registry, time_left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

/// One of the workers of a scope.
#[derive(Clone)]
pub(crate) struct Member {
    pub scope: Arc<Scope>,
    pub id: WorkerId,
    pub stop: Arc<Stop>,
}

/// The place of a worker, which the scope gets back when this is dropped. So keep it until the thread of the worker has ended, however long the
/// script has been over.
pub(super) struct Slot(pub Member);

impl Drop for Slot {
    fn drop(&mut self) {
        let Member { scope, id, .. } = &self.0;
        let mut registry = scope.lock();
        // They have nobody left to work for.
        registry.stop(&registry.below(*id));
        registry.workers.remove(id);
        drop(registry);
        scope.has_changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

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
        let slot = scope.admit(None).unwrap();
        scope.stop_all();
        scope.wait_at_end(Duration::ZERO);
        assert_eq!(scope.admit(None).err(), Some(Refused::TooMany));
        assert!(!scope.wait_for_all(Duration::ZERO));
        // It waits only once for one that does not end.
        scope.wait_at_end(Duration::from_secs(1000));
        drop(slot);
        assert!(scope.wait_for_all(Duration::ZERO));
        assert!(scope.admit(None).is_ok());
    }

    #[test]
    fn new_limits_keep_what_is_there() {
        let scope = scope(1);
        let slot = scope.admit(None).unwrap();
        scope.set_limits(WorkerLimits {
            workers: 2,
            copied_bytes: 0,
        });
        assert_eq!(scope.count(), 1);
        let _second = scope.admit(None).unwrap();
        assert_eq!(scope.admit(None).err(), Some(Refused::TooMany));
        drop(slot);
        assert_eq!(scope.count(), 1);
    }

    #[test]
    fn a_script_waits_only_once_for_what_does_not_end() {
        let scope = scope(3);
        let slot = scope.admit(None).unwrap();
        let between = scope.admit(Some(slot.0.id)).unwrap();
        let _below = scope.admit(Some(between.0.id)).unwrap();
        let stopped = scope.stop(slot.0.id);
        // Nothing connects the others any more.
        drop(between);
        scope.wait_for(&stopped, Duration::ZERO, || false);
        scope.wait_for(&stopped, Duration::from_secs(1000), || false);
        // Neither for this nor for what it has started.
        scope.wait_at_end(Duration::from_secs(1000));
        assert_eq!(scope.count(), 2);
    }

    #[test]
    fn a_wait_that_is_given_up_leaves_the_worker_to_the_end() {
        let scope = scope(1);
        let slot = scope.admit(None).unwrap();
        let stopped = scope.stop(slot.0.id);
        let looks = Cell::new(0);
        scope.wait_for(&stopped, Duration::from_secs(1000), || {
            looks.replace(looks.get() + 1) == 2
        });
        assert!(!scope.lock().workers[&slot.0.id].is_left_behind);
    }

    #[test]
    fn what_is_stopped_starts_nothing_more() {
        let scope = scope(10);
        let parent = scope.admit(None).unwrap();
        let child = scope.admit(Some(parent.0.id)).unwrap();
        let grandchild = scope.admit(Some(child.0.id)).unwrap();
        let other = scope.admit(None).unwrap();
        scope.stop(child.0.id);
        assert!(grandchild.0.stop.is_stopped() && !parent.0.stop.is_stopped());
        assert_eq!(
            scope.admit(Some(grandchild.0.id)).err(),
            Some(Refused::Stopped)
        );
        let second = scope.admit(Some(parent.0.id)).unwrap();
        drop(parent);
        assert!(second.0.stop.is_stopped() && !other.0.stop.is_stopped());
        scope.stop_all();
        assert!(other.0.stop.is_stopped());
    }
}
