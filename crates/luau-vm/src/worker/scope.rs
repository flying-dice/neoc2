//! What a script has together with all of its workers, and theirs: how many there can be, how much memory their copies can have, and who is still
//! there. It belongs to the VM of the script and outlives each run, because a worker can too.

use std::{
    collections::BTreeMap,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use super::stop::Stop;
use crate::{budget::Budget, typed::drop_quietly};

/// What a script and all of its workers can have together, those that its workers start included. See
/// [`Vm::add_workers`](crate::Vm::add_workers).
///
/// The limits of a VM are apart from these: each worker has those that its own VM got with [`Vm::limit`](crate::Vm::limit).
/// Neither says how much memory the process needs: a native library can allocate what it likes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerLimits {
    /// How many workers there can be at once. One counts until its thread has ended, also after the script has.
    pub workers: usize,
    /// How many bytes the arguments and results can have that are on their way between VMs. They count from before they are copied until the other
    /// VM has them.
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
    most_workers: usize,
    registry: Mutex<Registry>,
    /// Told when a worker leaves the registry.
    has_left: Condvar,
}

/// No two workers of a scope have the same.
pub(crate) type WorkerId = u64;

#[derive(Default)]
struct Registry {
    workers: BTreeMap<WorkerId, Registered>,
    last_id: WorkerId,
    /// They have nothing left to do but to end.
    ending: Vec<JoinHandle<()>>,
}

struct Registered {
    /// The worker that started it. Nothing if the script did.
    parent: Option<WorkerId>,
    stop: Arc<Stop>,
    /// Nothing until the thread has started.
    thread: Option<JoinHandle<()>>,
    /// A script has ended without it. No other waits for it again.
    is_left_behind: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum Refused {
    /// Who asks has been stopped itself.
    Stopped,
    TooMany,
}

impl Registry {
    /// Also those that these have started. Needs no room anywhere, and waits for nothing.
    fn stop_below(&self, parent: WorkerId) {
        for (id, worker) in &self.workers {
            if worker.parent == Some(parent) {
                worker.stop.stop();
                self.stop_below(*id);
            }
        }
    }
}

impl Scope {
    pub fn new(limits: WorkerLimits) -> Arc<Self> {
        Arc::new(Self {
            copy_budget: Budget::new(limits.copied_bytes),
            most_workers: limits.workers,
            registry: Mutex::default(),
            has_left: Condvar::new(),
        })
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a place for a worker, for its thread to keep. The registry is locked for this and for each stop, so none is missed.
    pub(super) fn admit(self: &Arc<Self>, parent: Option<WorkerId>) -> Result<Slot, Refused> {
        let mut registry = self.lock();
        let is_stopped = parent.is_some_and(|parent| {
            let parent = registry.workers.get(&parent);
            parent.is_none_or(|parent| parent.stop.is_stopped())
        });
        if is_stopped {
            return Err(Refused::Stopped);
        }
        registry.ending.retain(|thread| !thread.is_finished());
        if registry.workers.len() + registry.ending.len() >= self.most_workers {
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
                thread: None,
                is_left_behind: false,
            },
        );
        Ok(Slot {
            scope: self.clone(),
            id,
            stop,
        })
    }

    pub(super) fn keep_thread(&self, id: WorkerId, thread: JoinHandle<()>) {
        let mut registry = self.lock();
        match registry.workers.get_mut(&id) {
            Some(worker) => worker.thread = Some(thread),
            // It was quicker.
            None => registry.ending.push(thread),
        }
    }

    /// Stops this worker and those below it, whatever they are doing.
    pub(super) fn stop(&self, id: WorkerId) {
        let registry = self.lock();
        if let Some(worker) = registry.workers.get(&id) {
            worker.stop.stop();
        }
        registry.stop_below(id);
    }

    pub(super) fn stop_all(&self) {
        for worker in self.lock().workers.values() {
            worker.stop.stop();
        }
    }

    pub(super) fn stop_below(&self, id: WorkerId) {
        self.lock().stop_below(id);
    }

    pub(super) fn most_workers(&self) -> usize {
        self.most_workers
    }

    /// How many have not ended.
    pub fn count(&self) -> usize {
        self.lock().workers.len()
    }

    /// Waits for a worker to end. Returns whether it has in this time.
    pub(super) fn wait_for(&self, id: WorkerId, time: Duration) -> bool {
        self.wait_while(time, |registry| registry.workers.contains_key(&id))
    }

    /// Waits until there is room for another worker, or until this time is over.
    pub(super) fn wait_for_room(&self, time: Duration) {
        self.wait_while(time, |registry| registry.workers.len() >= self.most_workers);
    }

    pub fn wait_for_all(&self, time: Duration) -> bool {
        self.wait_while(time, |registry| !registry.workers.is_empty())
    }

    /// Waits for all but those that this has waited for in vain before.
    pub(super) fn wait_at_end(&self, time: Duration) {
        let is_over = self.wait_while(time, |registry| {
            registry
                .workers
                .values()
                .any(|worker| !worker.is_left_behind)
        });
        if !is_over {
            for worker in self.lock().workers.values_mut() {
                worker.is_left_behind = true;
            }
        }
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
                .has_left
                .wait_timeout(registry, time_left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let ending = std::mem::take(&mut registry.ending);
        drop(registry);
        for thread in ending {
            // Rust has shown the panic already, if there was one.
            drop_quietly(thread.join());
        }
        true
    }
}

/// The place of a worker, which the scope gets back when this is dropped. Its thread does so last of all, however long the script has been over.
pub(super) struct Slot {
    scope: Arc<Scope>,
    pub id: WorkerId,
    pub stop: Arc<Stop>,
}

impl Slot {
    pub fn scope(&self) -> &Arc<Scope> {
        &self.scope
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut registry = self.scope.lock();
        // They have nobody left to work for.
        registry.stop_below(self.id);
        let worker = registry.workers.remove(&self.id);
        registry
            .ending
            .extend(worker.and_then(|worker| worker.thread));
        drop(registry);
        self.scope.has_left.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(workers: usize) -> Arc<Scope> {
        Scope::new(WorkerLimits {
            workers,
            ..WorkerLimits::default()
        })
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
    fn what_is_stopped_starts_nothing_more() {
        let scope = scope(10);
        let parent = scope.admit(None).unwrap();
        let child = scope.admit(Some(parent.id)).unwrap();
        let grandchild = scope.admit(Some(child.id)).unwrap();
        let other = scope.admit(None).unwrap();
        scope.stop(child.id);
        assert!(grandchild.stop.is_stopped() && !parent.stop.is_stopped());
        assert_eq!(
            scope.admit(Some(grandchild.id)).err(),
            Some(Refused::Stopped)
        );
        let second = scope.admit(Some(parent.id)).unwrap();
        drop(parent);
        assert!(second.stop.is_stopped() && !other.stop.is_stopped());
        scope.stop_all();
        assert!(other.stop.is_stopped());
    }
}
