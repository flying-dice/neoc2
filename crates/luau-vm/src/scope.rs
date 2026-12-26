//! One record of a script and all of its workers, with one lock: who is still there, who is below whom, and who is over. So the end of one, which
//! is also that of all below it, is one step that nobody sees half of.
//!
//! It belongs to the VM of the script and outlives each run, because the thread of a worker can too. Nothing blocks while it holds the lock, and
//! nothing is woken under it, because what that wakes can belong to a host.

use std::{
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::Notify;

use crate::{
    budget::Budget,
    copied::Failure,
    run_end::{NotDone, RAISE_END, block_on},
    state::abort_on_panic,
    vm::Error,
};

/// What a script and all of its workers can have together, those that its workers start included. See
/// [`Vm::add_workers`](crate::Vm::add_workers).
///
/// The limit of memory of a VM is apart from these: each worker has the one that its own VM got with [`Vm::limit`](crate::Vm::limit).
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
    /// Told when somebody leaves the registry.
    has_changed: Notify,
}

struct Registry {
    max_workers: usize,
    /// The script while it runs, and all workers whose thread has not ended, also those of a script before.
    members: Vec<Member>,
}

struct Member {
    end: RunEnd,
    /// Luau's `interrupt` in its VM, from [`RunEnd::attach`] to [`RunEnd::detach`].
    interrupt: Option<&'static AtomicPtr<()>>,
}

impl Registry {
    fn has_room(&self) -> bool {
        self.count_workers() < self.max_workers
    }

    fn count_workers(&self) -> usize {
        let members = self.members.iter();
        members.filter(|member| !member.end.is_script()).count()
    }

    fn member(&mut self, end: &RunEnd) -> Option<&mut Member> {
        self.members.iter_mut().find(|member| member.end.is(end))
    }
}

/// When the run of a script or of a worker is over, for all that waits on its behalf, and what the host of the script hears of it. `run_end.rs` has
/// the ways to wait.
///
/// One is over once, for the first reason that comes up, and with it are all below. Nothing goes up, except that a worker which fails ends the script.
#[derive(Clone)]
pub(crate) struct RunEnd(Arc<Node>);

struct Node {
    scope: Arc<Scope>,
    /// All above this, from the script down. Empty for the script. It has all of them, because those between can be gone.
    above: Vec<RunEnd>,
    /// That of the script, which counts for all. No worker has one of its own.
    deadline: Option<Instant>,
    /// Set once, under the lock of the registry, together with that of all below.
    end: OnceLock<(Reason, Instant)>,
    /// Wakes all that wait when the run is over.
    has_ended: Notify,
    /// See [`RunEnd::has_told_script`].
    has_told_script: AtomicBool,
    /// Only of the script: the first error that ended a worker.
    worker_failure: OnceLock<Arc<Failure>>,
    /// Only of the script: whether a coroutine that is not a part of it, or not of a worker, did not catch an error. The script goes on, but has failed
    /// when it ends.
    has_failed_task: AtomicBool,
}

/// Why a run is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reason {
    /// Nothing of the script is left to run. After an error of its own, that is when its cleanup is done.
    Finished,
    /// The time of the script, or the memory of this VM. The limiter has the text.
    Limit,
    /// Somebody else has ended it: what is above it is over, a worker has failed, this one could not start, or it was the host.
    Stopped,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Refused {
    /// Who asks has been stopped itself.
    Stopped,
    TooMany,
}

/// How long to wait for the workers of a script after its end. Luau code ends at once. But nothing can stop what is listed in `run_end.rs`, such as a
/// function of Rust that sleeps or reads. The thread of that ends when it returns, or with the program.
const LONGEST_CLEANUP: Duration = Duration::from_secs(5);

impl Scope {
    pub fn new(limits: WorkerLimits) -> Arc<Self> {
        Arc::new(Self {
            copy_budget: Budget::new(limits.copied_bytes),
            registry: Mutex::new(Registry {
                max_workers: limits.workers,
                members: Vec::new(),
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

    /// The run of a script, and so of all of its workers. There is one at a time.
    pub fn start_script(self: &Arc<Self>, deadline: Option<Instant>) -> Slot {
        let end = self.new_end(Vec::new(), deadline);
        Self::add(&mut self.lock(), end)
    }

    fn new_end(self: &Arc<Self>, above: Vec<RunEnd>, deadline: Option<Instant>) -> RunEnd {
        RunEnd(Arc::new(Node {
            scope: self.clone(),
            above,
            deadline,
            end: OnceLock::new(),
            has_ended: Notify::new(),
            has_told_script: AtomicBool::new(false),
            worker_failure: OnceLock::new(),
            has_failed_task: AtomicBool::new(false),
        }))
    }

    fn add(registry: &mut Registry, end: RunEnd) -> Slot {
        registry.members.push(Member {
            end: end.clone(),
            interrupt: None,
        });
        Slot { end }
    }

    /// Makes a place for a worker, for what waits for its thread to keep. It is below whoever starts it.
    pub fn admit(self: &Arc<Self>, starter: &RunEnd) -> Result<Slot, Refused> {
        if starter.is_over() {
            return Err(Refused::Stopped);
        }
        let above = [&starter.0.above[..], &[starter.clone()]].concat();
        let end = self.new_end(above, starter.0.deadline);
        let mut registry = self.lock();
        // Its end comes under the same lock, so it finds the new one or is found here.
        if starter.reason().is_some() {
            return Err(Refused::Stopped);
        }
        if !registry.has_room() {
            return Err(Refused::TooMany);
        }
        Ok(Self::add(&mut registry, end))
    }

    pub fn max_workers(&self) -> usize {
        self.lock().max_workers
    }

    /// How many have not ended.
    pub fn count_workers(&self) -> usize {
        self.lock().count_workers()
    }

    /// The script that runs now.
    pub fn script(&self) -> Option<RunEnd> {
        let registry = self.lock();
        let mut ends = registry.members.iter().map(|member| &member.end);
        ends.find(|end| end.is_script()).cloned()
    }

    /// Waits until there is room for another worker. Fails if there is none after this time, or if the run ends before.
    pub fn wait_for_room(&self, end: &RunEnd, time: Duration) -> Result<(), NotDone> {
        end.wait_until(
            Some(Instant::now() + time),
            self.wait_until(Registry::has_room),
        )
    }

    /// Waits until the threads of all workers below this have ended, which must be over, but not longer than until the end of its cleanup.
    pub fn wait_for_workers_below(&self, end: &RunEnd) {
        block_on(end.end_of_cleanup(), self.none_within(end, false));
    }

    /// As [`Self::wait_for_workers_below`], but for this one too, and not longer than its script goes on.
    pub fn wait_for_worker(&self, worker: &RunEnd, script: &RunEnd) {
        let gone = self.none_within(worker, true);
        let _: Result<(), NotDone> = script.wait_until(worker.end_of_cleanup(), gone);
    }

    async fn none_within(&self, end: &RunEnd, counts_itself: bool) {
        self.wait_until(|registry| {
            let mut ends = registry.members.iter().map(|member| &member.end);
            !ends.any(|other| other.is_within(end) && (counts_itself || !other.is(end)))
        })
        .await;
    }

    /// For the host, after the script. Returns whether all have ended in this time.
    pub fn wait_for_all(&self, time: Duration) -> bool {
        // Nothing if that is later than a clock can tell.
        let last = Instant::now().checked_add(time);
        let none_left = self.wait_until(|registry| registry.count_workers() == 0);
        block_on(last, none_left).is_some()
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

/// The place of a script or worker, which the scope gets back when this is dropped. So keep that of a worker until its thread has ended, however long
/// the script has been over.
pub(crate) struct Slot {
    pub end: RunEnd,
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Those that it has started have nobody left to work for.
        self.end.end_for(Reason::Finished);
        let scope = &self.end.0.scope;
        scope
            .lock()
            .members
            .retain(|member| !member.end.is(&self.end));
        scope.has_changed.notify_waiters();
    }
}

impl RunEnd {
    fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn is_script(&self) -> bool {
        self.0.above.is_empty()
    }

    /// The script that this one works for, or this one if it is that.
    pub fn script(&self) -> &Self {
        self.0.above.first().unwrap_or(self)
    }

    /// Whether this is that one, or below it.
    fn is_within(&self, other: &Self) -> bool {
        self.is(other) || self.0.above.iter().any(|above| above.is(other))
    }

    /// Ends the run, whatever its script is doing or waiting for, and all below. Waits for nothing. The script cannot catch it. Does nothing if it is
    /// over already. When this returns, all below are over too, whoever has ended them.
    pub fn end_for(&self, reason: Reason) {
        let mut ended_below = Vec::new();
        {
            // Also if it is over already: who does that may be halfway through those below.
            let registry = self.0.scope.lock();
            let now = Instant::now();
            if self.0.end.set((reason, now)).is_err() {
                return;
            }
            for member in &registry.members {
                let is_this = member.end.is(self);
                if !is_this {
                    if !member.end.is_within(self)
                        || member.end.0.end.set((Reason::Stopped, now)).is_err()
                    {
                        continue;
                    }
                    ended_below.push(member.end.clone());
                }
                // One that has finished runs nothing more.
                if let Some(interrupt) = member.interrupt
                    && !(is_this && reason == Reason::Finished)
                {
                    interrupt.store(RAISE_END, Ordering::Release);
                }
            }
        }
        self.wake_all();
        ended_below.iter().for_each(Self::wake_all);
    }

    /// The only place that wakes who waits for an end. That can be a waker of a host, which may look at this again at once. If it panics, others
    /// would wait for ever, so that ends the process, as a panic in other functions that a host gives us.
    fn wake_all(&self) {
        abort_on_panic(|| self.0.has_ended.notify_waiters());
    }

    /// Whether the run is over, so that nobody needs what is done for it.
    pub fn is_over(&self) -> bool {
        self.end_if_past_deadline();
        self.reason().is_some()
    }

    /// The watchdog may need a moment, in which the script could do something.
    pub fn end_if_past_deadline(&self) {
        if self.is_past_deadline() {
            self.script().end_for(Reason::Limit);
        }
    }

    pub fn is_past_deadline(&self) -> bool {
        let deadline = self.0.deadline;
        deadline.is_some_and(|deadline| deadline <= Instant::now())
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.0.deadline
    }

    pub fn reason(&self) -> Option<Reason> {
        self.0.end.get().map(|(reason, _)| *reason)
    }

    /// Until when to wait for what the run has left. `None` before its end.
    pub fn end_of_cleanup(&self) -> Option<Instant> {
        self.0.end.get().map(|(_, at)| *at + LONGEST_CLEANUP)
    }

    /// Waits for the end. As for all futures, what wakes this must not block: it can run on the one thread that ends runs in time. A panic there
    /// ends the process.
    pub async fn over(&self) {
        // From here on it hears of the end, also before the first poll.
        let has_ended = self.0.has_ended.notified();
        if !self.is_over() {
            has_ended.await;
        }
    }

    /// Lets the end of the run stop the script of a VM through this, which is Luau's `interrupt` there.
    ///
    /// # Safety
    /// It must be there until [`Self::detach`].
    pub unsafe fn attach(&self, interrupt: &'static AtomicPtr<()>) {
        let mut registry = self.0.scope.lock();
        if self.reason().is_some() {
            interrupt.store(RAISE_END, Ordering::Release);
        }
        if let Some(member) = registry.member(self) {
            member.interrupt = Some(interrupt);
        }
    }

    pub fn detach(&self) {
        if let Some(member) = self.0.scope.lock().member(self) {
            member.interrupt = None;
        }
    }

    /// Whether the script has got an error because the run is over. What goes wrong in it from then on comes of that.
    pub fn has_told_script(&self) -> bool {
        self.0.has_told_script.load(Ordering::Relaxed)
    }

    /// For an error that the script gets because the run is over. There are only two: from a wait that the end cut short, and that of `raise_at_end`.
    pub fn tell_script(&self) {
        self.0.has_told_script.store(true, Ordering::Relaxed);
    }

    /// Only what the script hears from here on counts for [`Self::has_told_script`].
    pub fn forget_told_script(&self) {
        self.0.has_told_script.store(false, Ordering::Relaxed);
    }

    /// Something that this or a worker had begun has failed, and all go on.
    pub fn task_failed(&self) {
        let script = self.script();
        script.0.has_failed_task.store(true, Ordering::Relaxed);
    }

    /// Ends the script, and so all of its workers.
    pub fn worker_failed(&self, failure: Arc<Failure>) {
        let script = self.script();
        // In this order, whoever sees the end finds the reason.
        if script.0.worker_failure.set(failure).is_ok() {
            script.end_for(Reason::Stopped);
        }
    }

    /// The first error that ended a worker, if one has.
    pub fn worker_failure(&self) -> Option<&Arc<Failure>> {
        self.script().0.worker_failure.get()
    }

    /// How a script went that has ended without an error of its own.
    pub fn result(&self) -> Result<(), Error> {
        if let Some(failure) = self.worker_failure() {
            return Err(failure.to_string());
        }
        if self.0.has_failed_task.load(Ordering::Relaxed) {
            return Err("a task of the script failed".into());
        }
        Ok(())
    }
}

/// Ends the script that a [`Vm`](crate::Vm) runs, from any thread. See [`Vm::stopper`](crate::Vm::stopper).
#[derive(Clone)]
pub struct Stopper(pub(crate) Arc<Scope>);

impl Stopper {
    /// Ends the script and its workers, wherever they are, and waits for nothing. They cannot catch it. If no script runs, this does nothing.
    pub fn stop(&self) {
        if let Some(script) = self.0.script() {
            script.end_for(Reason::Stopped);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        future::pending,
        pin::pin,
        task::{Context, Wake},
        thread,
    };

    use super::*;

    /// A script that nothing limits.
    pub fn script() -> Slot {
        Scope::new(WorkerLimits::default()).start_script(None)
    }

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
        let script = scope.start_script(None);
        let slot = scope.admit(&script.end).unwrap();
        drop(script);
        let next = scope.start_script(None);
        assert_eq!(scope.admit(&next.end).err(), Some(Refused::TooMany));
        assert!(!scope.wait_for_all(Duration::ZERO));
        drop(slot);
        assert!(scope.wait_for_all(Duration::ZERO));
        assert!(scope.admit(&next.end).is_ok());
    }

    #[test]
    fn new_limits_keep_what_is_there() {
        let scope = scope(1);
        let script = scope.start_script(None);
        let slot = scope.admit(&script.end).unwrap();
        scope.set_limits(WorkerLimits {
            workers: 2,
            copied_bytes: 0,
        });
        assert_eq!(scope.count_workers(), 1);
        let _second = scope.admit(&script.end).unwrap();
        assert_eq!(scope.admit(&script.end).err(), Some(Refused::TooMany));
        drop(slot);
        assert_eq!(scope.count_workers(), 1);
    }

    #[test]
    fn those_that_have_gone_leave_nothing() {
        let scope = scope(1);
        let script = scope.start_script(None);
        for _ in 0..10_000 {
            drop(scope.admit(&script.end).unwrap());
        }
        assert_eq!(scope.lock().members.len(), 1);
        drop(script);
        assert_eq!(scope.lock().members.len(), 0);
    }

    #[test]
    fn a_wait_is_for_those_below_and_no_others() {
        let scope = scope(4);
        let script = scope.start_script(None);
        let _other = scope.admit(&script.end).unwrap();
        let slot = scope.admit(&script.end).unwrap();
        let end = slot.end.clone();
        let between = scope.admit(&end).unwrap();
        let below = scope.admit(&between.end).unwrap();
        end.end_for(Reason::Stopped);
        // The one below is still found without these.
        drop((slot, between));
        thread::scope(|threads| {
            threads.spawn(|| {
                thread::sleep(Duration::from_millis(10));
                drop(below);
            });
            scope.wait_for_worker(&end, &script.end);
            assert_eq!(scope.count_workers(), 1);
        });
        assert!(!script.end.is_over());
    }

    #[test]
    fn what_is_over_starts_nothing_more() {
        let scope = scope(10);
        let script = scope.start_script(None);
        let parent = scope.admit(&script.end).unwrap();
        let child = scope.admit(&parent.end).unwrap();
        let end = parent.end.clone();
        drop(parent);
        assert!(child.end.is_over() && !script.end.is_over());
        assert_eq!(scope.admit(&child.end).err(), Some(Refused::Stopped));
        assert_eq!(scope.admit(&end).err(), Some(Refused::Stopped));
    }

    #[test]
    fn an_end_reaches_all_below_and_none_above() {
        let scope = scope(10);
        let script = scope.start_script(None);
        let [middle, other] = [(); 2].map(|()| scope.admit(&script.end).unwrap());
        let bottom = scope.admit(&middle.end).unwrap();
        // Those below are still found when what is between has gone.
        let end = middle.end.clone();
        let last = scope.admit(&bottom.end).unwrap();
        drop(bottom);
        assert!(last.end.is_over() && !middle.end.is_over());
        let bottom = scope.admit(&middle.end).unwrap();
        end.end_for(Reason::Finished);
        assert_eq!(end.reason(), Some(Reason::Finished));
        assert_eq!(bottom.end.reason(), Some(Reason::Stopped));
        assert!(!script.end.is_over() && !other.end.is_over());
        script.end.end_for(Reason::Finished);
        assert!(other.end.is_over());
    }

    #[test]
    fn the_first_reason_counts() {
        let script = script();
        script.end.end_for(Reason::Limit);
        script.end.end_for(Reason::Finished);
        assert_eq!(script.end.reason(), Some(Reason::Limit));
    }

    /// Whoever ends one can count on it that nothing below goes on, also if another has ended a part of that at the same time.
    #[test]
    fn all_below_are_over_when_any_of_two_ends_returns() {
        static NOTHING: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
        for _ in 0..500 {
            let scope = scope(10);
            let script = scope.start_script(None);
            let middle = scope.admit(&script.end).unwrap();
            let bottom = scope.admit(&middle.end).unwrap();
            NOTHING.store(std::ptr::null_mut(), Ordering::Relaxed);
            // SAFETY: a static is always there.
            unsafe { bottom.end.attach(&NOTHING) };
            thread::scope(|threads| {
                for end in [&middle.end, &script.end] {
                    threads.spawn(|| {
                        end.end_for(Reason::Stopped);
                        assert!(bottom.end.reason().is_some());
                        assert_eq!(NOTHING.load(Ordering::Acquire), RAISE_END);
                    });
                }
            });
        }
    }

    /// A waker of a host can do anything, so it must not come before the rest of the end.
    #[test]
    fn all_below_are_over_before_anybody_is_woken() {
        struct Look {
            below: RunEnd,
            was_over: AtomicBool,
        }

        impl Wake for Look {
            fn wake(self: Arc<Self>) {
                self.was_over.store(self.below.is_over(), Ordering::Relaxed);
            }
        }

        let scope = scope(2);
        let script = scope.start_script(None);
        let below = scope.admit(&script.end).unwrap();
        let look = Arc::new(Look {
            below: below.end.clone(),
            was_over: AtomicBool::new(false),
        });
        let mut over = pin!(script.end.over());
        let waker = look.clone().into();
        assert!(
            over.as_mut()
                .poll(&mut Context::from_waker(&waker))
                .is_pending()
        );
        script.end.end_for(Reason::Stopped);
        assert!(look.was_over.load(Ordering::Relaxed));
    }

    /// Otherwise a wait that begins as the run ends would go on for ever.
    #[test]
    fn neither_a_wait_nor_a_worker_misses_an_end_at_the_same_time() {
        for _ in 0..500 {
            let scope = scope(1);
            let script = scope.start_script(None);
            thread::scope(|threads| {
                let wait = threads.spawn(|| script.end.wait(pending::<()>()));
                let below = threads.spawn(|| {
                    let worker = scope.admit(&script.end).ok()?;
                    worker.end.wait(pending::<()>())
                });
                script.end.end_for(Reason::Stopped);
                assert_eq!((wait.join().unwrap(), below.join().unwrap()), (None, None));
            });
        }
    }

    /// The watchdog only comes a moment later, and here never.
    #[test]
    fn the_time_of_the_script_counts_at_once_for_all() {
        let scope = scope(2);
        let script = scope.start_script(Some(Instant::now() + Duration::from_millis(5)));
        let worker = scope.admit(&script.end).unwrap();
        thread::sleep(Duration::from_millis(5));
        assert!(worker.end.is_over());
        assert_eq!(script.end.reason(), Some(Reason::Limit));
        assert_eq!(worker.end.reason(), Some(Reason::Stopped));
    }

    #[test]
    fn a_worker_that_fails_ends_the_script_with_the_first_error() {
        let scope = scope(2);
        let script = scope.start_script(None);
        let worker = scope.admit(&script.end).unwrap();
        for error in ["first", "second"] {
            worker.end.worker_failed(Failure::Fixed(error).into());
        }
        assert!(worker.end.is_over());
        assert_eq!(script.end.result(), Err("first".into()));
    }

    #[test]
    fn a_stopper_ends_the_script_that_runs() {
        let scope = scope(2);
        let stopper = Stopper(scope.clone());
        stopper.stop();
        let first = scope.start_script(None);
        let worker = scope.admit(&first.end).unwrap();
        stopper.stop();
        assert!(worker.end.is_over());
        drop(first);
        assert!(!scope.start_script(None).end.is_over());
    }
}
