//! Which coroutine runs next. The loop in `tasks.rs` owns this, on the thread that runs the script, and nothing here
//! calls Luau.
//!
//! As in Lute, this is a plain list: a coroutine can be in it any number of times, and nothing takes it out before its turn. Whoever gets a turn looks what
//! has become of the coroutine since.
//!
//! What has finished waiting comes in the order of Lute and libuv, which shows when a script was busy meanwhile. A call goes on until it waits as soon as a script makes it, so what it has given to
//! other threads finishes while the script is busy. Calls then go on in the order in which they were woken, and times come last. That is why the calls are no tasks of tokio, which has an order of its own.

use std::{
    any::Any,
    cmp::{Ordering, Reverse},
    collections::{BinaryHeap, HashMap, TryReserveError, VecDeque, binary_heap::PeekMut},
    ffi::c_int,
    future::{pending, poll_fn},
    io,
    pin::{Pin, pin},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::AcqRel},
    },
    task::{Context, Poll, Wake},
    thread::{self, ThreadId},
    time::Instant,
};

use luau_sys::lua_State;
use tokio::{
    runtime::{Builder, Handle, LocalOptions, LocalRuntime},
    sync::Notify,
    time::timeout_at,
};

use crate::{
    state::{Returned, State},
    stop::Stop,
    typed::drop_quietly,
};

/// Gives the script what an async Rust function returned, or raises its error.
pub(crate) type Finish = Box<dyn for<'call> FnOnce(State<'call>) -> Returned<'call>>;
/// A call of an async Rust function. It never panics: a script would wait for it for ever. `typed.rs` catches what the function does.
pub(crate) type Call = Pin<Box<dyn Future<Output = Finish>>>;

/// The `reference` beside it keeps it valid.
pub(crate) type Coroutine = *mut lua_State;

#[must_use = "Luau keeps what `reference` refers to until it is released"]
pub(crate) struct Turn {
    pub coroutine: Coroutine,
    /// In Luau's registry: the coroutine.
    pub reference: c_int,
    pub resume_with: ResumeWith,
    /// From [`State::keep_for_turn`].
    pub kept: Option<Box<dyn Any>>,
}

/// What is on top of the stack of a coroutine for its turn.
pub(crate) enum ResumeWith {
    /// So many values.
    Values(c_int),
    Error,
}

/// What a coroutine gets when its wait ends, and then a [`Turn`]. [`Schedule::take_ended_waits`] gives those that have ended.
#[must_use = "Luau keeps what `reference` refers to until it is released"]
pub(crate) struct EndedWait {
    pub coroutine: Coroutine,
    /// In Luau's registry: the coroutine, or a table with it and what the call needs.
    pub reference: c_int,
    pub result: WaitResult,
}

pub(crate) enum WaitResult {
    /// Its time is up, and so many values are on top of its stack already.
    Values(c_int),
    /// Its time is up. It gets how many seconds that took.
    SecondsSince(Instant),
    /// What this call has returned.
    ResultOf(Finish),
}

impl EndedWait {
    /// For one that nobody takes. What a call has returned can panic when it is dropped.
    pub fn into_reference(self) -> c_int {
        drop_quietly(self.result);
        self.reference
    }
}

struct WaitingCall {
    coroutine: Coroutine,
    reference: c_int,
    call: Call,
    /// If the call has finished before anybody asked for its result.
    finish: Option<Finish>,
    waker: Arc<CallWaker>,
    /// How often it went on in this round of [`Schedule::take_finished`].
    polls: (usize, u8),
}

/// More only happens in a call that wakes itself again and again. Others and the script have their turn then.
const MOST_POLLS: u8 = 16;

/// The calls that can go on.
#[derive(Default)]
struct Woken {
    ids: Mutex<WokenIds>,
    is_there_one: Notify,
}

#[derive(Default)]
struct WokenIds {
    /// In the order in which they were woken.
    now: VecDeque<usize>,
    /// Those that go on in the next [`Schedule::take_ended_waits`].
    next_time: VecDeque<usize>,
    /// The thread that is in [`Schedule::take_finished`]. What others finish meanwhile is for the next time, as in libuv. Otherwise it would be chance whether a call that asks another thread
    /// twice is before a time that has come.
    taken_by: Option<ThreadId>,
}

impl Woken {
    fn add(&self, id: usize) {
        let mut ids = self.ids();
        match ids.taken_by {
            Some(thread) if thread != thread::current().id() => ids.next_time.push_back(id),
            _ => ids.now.push_back(id),
        }
        drop(ids);
        self.is_there_one.notify_one();
    }

    fn ids(&self) -> MutexGuard<'_, WokenIds> {
        self.ids.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct CallWaker {
    id: usize,
    /// Whether it is in `woken`.
    is_woken: AtomicBool,
    woken: Arc<Woken>,
}

impl Wake for CallWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.is_woken.swap(true, AcqRel) {
            self.woken.add(self.id);
        }
    }
}

impl WaitingCall {
    /// Nothing if it still waits.
    fn go_on(&mut self, runtime: &LocalRuntime) -> Option<Finish> {
        if let Some(finish) = self.finish.take() {
            return Some(finish);
        }
        // From now on it can be woken again. Whatever others did before they woke it, also while it was in `woken` already, is there for the call.
        self.waker.is_woken.swap(false, AcqRel);
        let waker = self.waker.clone().into();
        // Each time, tokio lets it do as much as a task before the others have their turn.
        let polled = runtime.block_on(poll_fn(|_| {
            Poll::Ready(self.call.as_mut().poll(&mut Context::from_waker(&waker)))
        }));
        match polled {
            Poll::Ready(finish) => Some(finish),
            Poll::Pending => None,
        }
    }

    /// What the call holds may need the runtime to be dropped, which is there whenever a call has started. It can borrow texts of Luau, so it must be gone before anything releases them.
    fn drop_call(self, runtime: Option<&LocalRuntime>) {
        let _entered = runtime.map(LocalRuntime::enter);
        drop_quietly((self.call, self.finish));
    }
}

/// Of two for the same moment, the one that was scheduled first comes first.
type Moment = (Instant, usize);

struct Timer {
    moment: Reverse<Moment>,
    waited: EndedWait,
}

impl Timer {
    fn time(&self) -> Instant {
        self.moment.0.0
    }
}

/// A [`BinaryHeap`] gives the greatest first, which is the earliest here.
impl Ord for Timer {
    fn cmp(&self, other: &Self) -> Ordering {
        self.moment.cmp(&other.moment)
    }
}

impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        self.moment == other.moment
    }
}

impl Eq for Timer {}

/// A script can make each of these lists as long as it likes, with one coroutine. So they only grow after a `reserve` function has asked for memory.
pub(crate) struct Schedule {
    /// The time when the current turn started. All of a turn counts from it, as in Lute, however long the turn takes.
    now: Instant,
    turns: VecDeque<Turn>,
    timers: BinaryHeap<Timer>,
    calls: HashMap<usize, WaitingCall>,
    woken: Arc<Woken>,
    /// The last number that a timer or call got in this schedule.
    last_number: usize,
    last_round: usize,
    /// What times and calls wait with. Made when a script first needs it, and gone at its end.
    runtime: Option<LocalRuntime>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            now: Instant::now(),
            turns: VecDeque::new(),
            timers: BinaryHeap::new(),
            calls: HashMap::new(),
            woken: Arc::default(),
            last_number: 0,
            last_round: 0,
            runtime: None,
        }
    }
}

impl Schedule {
    pub fn now(&self) -> Instant {
        self.now
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty() && self.timers.is_empty() && self.calls.is_empty()
    }

    /// Before each [`Self::add`].
    pub fn reserve_turn(&mut self) -> Result<(), TryReserveError> {
        self.turns.try_reserve(1)
    }

    /// Before each [`Self::add_at`].
    pub fn reserve_timer(&mut self) -> Result<(), TryReserveError> {
        self.timers.try_reserve(1)
    }

    /// Before each [`Self::add_after`].
    pub fn reserve_call(&mut self) -> Result<(), TryReserveError> {
        self.calls.try_reserve(1)
    }

    /// Resumes it after those that already have their turn.
    pub fn add(&mut self, turn: Turn) {
        self.turns.push_back(turn);
    }

    /// Resumes it at this time, or as soon after as it can.
    pub fn add_at(&mut self, time: Instant, waited: EndedWait) {
        let moment = Reverse((time, self.next_number()));
        self.timers.push(Timer { moment, waited });
    }

    /// Resumes it once the call has finished. The call starts now, but nobody gets its result before the next [`Self::take_ended_waits`].
    pub fn add_after(&mut self, call: Call, coroutine: Coroutine, reference: c_int) {
        let id = self.next_number();
        let waker = Arc::new(CallWaker {
            id,
            is_woken: AtomicBool::new(false),
            woken: self.woken.clone(),
        });
        let waiting = self.calls.entry(id).insert_entry(WaitingCall {
            coroutine,
            reference,
            call,
            finish: None,
            waker: waker.clone(),
            polls: (0, 0),
        });
        // If there is no runtime, `take_ended_waits` tells why.
        let is_waiting = runtime_or_start(&mut self.runtime).is_ok_and(|runtime| {
            let waiting = waiting.into_mut();
            waiting.finish = waiting.go_on(runtime);
            waiting.finish.is_none()
        });
        if !is_waiting {
            waker.wake();
        }
    }

    fn next_number(&mut self) -> usize {
        self.last_number += 1;
        self.last_number
    }

    pub fn next(&mut self) -> Option<Turn> {
        self.turns.pop_front()
    }

    /// Lets all calls go on, and returns those that have finished, and then those whose time has come. If nothing has its turn, this waits for
    /// the next of them, but not after `end`, nor once a host has stopped the script. If there is none, it waits for that. Where there is no memory to return all, the rest stays for the next time. It is an error only if there is none for a single one.
    pub fn take_ended_waits(
        &mut self,
        end: Option<Instant>,
        stop: Option<&Stop>,
    ) -> io::Result<Vec<EndedWait>> {
        let mut ready = Vec::new();
        loop {
            self.take_finished(&mut ready, stop)?;
            self.now = Instant::now();
            self.take_due(&mut ready)?;
            let is_over =
                end.is_some_and(|end| end <= self.now) || stop.is_some_and(Stop::is_stopped);
            let is_for_ever = self.is_empty() && end.is_none();
            if is_over || !ready.is_empty() || !self.turns.is_empty() || is_for_ever {
                return Ok(ready);
            }
            let next_time = self.timers.peek().map(Timer::time);
            let deadline = next_time.into_iter().chain(end).min().map(Into::into);
            let runtime = runtime_or_start(&mut self.runtime)?;
            runtime.block_on(async {
                let stopped = async {
                    match stop {
                        Some(stop) => stop.wait().await,
                        None => pending().await,
                    }
                };
                let mut stopped = pin!(stopped);
                let mut notified = pin!(self.woken.is_there_one.notified());
                let woken = poll_fn(|context| {
                    let is_ready = notified.as_mut().poll(context).is_ready()
                        || stopped.as_mut().poll(context).is_ready();
                    if is_ready {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                });
                match deadline {
                    Some(deadline) => drop(timeout_at(deadline, woken).await),
                    None => woken.await,
                }
            });
        }
    }

    /// Lets the calls go on until all of them wait for what has not happened yet, or a host has stopped the script.
    fn take_finished(
        &mut self,
        finished: &mut Vec<EndedWait>,
        stop: Option<&Stop>,
    ) -> io::Result<()> {
        // An async function can have started tasks of tokio, which go on after it.
        let has_tasks =
            (self.runtime.as_ref()).is_some_and(|runtime| runtime.metrics().num_alive_tasks() > 0);
        if self.calls.is_empty() && !has_tasks {
            return Ok(());
        }
        let runtime = runtime_or_start(&mut self.runtime)?;
        self.last_round += 1;
        self.woken.ids().taken_by = Some(thread::current().id());
        let mut result = Ok(());
        'all: loop {
            loop {
                if stop.is_some_and(Stop::is_stopped) {
                    break 'all;
                }
                if let Err(error) = finished.try_reserve(1) {
                    if finished.is_empty() {
                        result = Err(error.into());
                    }
                    break 'all;
                }
                let next = self.woken.ids().now.pop_front();
                let Some(id) = next else { break };
                // It can have finished since something woke it.
                let Some(waiting) = self.calls.get_mut(&id) else {
                    continue;
                };
                if waiting.polls.0 != self.last_round {
                    waiting.polls = (self.last_round, 0);
                }
                if waiting.polls.1 == MOST_POLLS {
                    self.woken.ids().next_time.push_back(id);
                    continue;
                }
                waiting.polls.1 += 1;
                let Some(finish) = waiting.go_on(runtime) else {
                    continue;
                };
                finished.push(EndedWait {
                    coroutine: waiting.coroutine,
                    reference: waiting.reference,
                    result: WaitResult::ResultOf(finish),
                });
                if let Some(waiting) = self.calls.remove(&id) {
                    waiting.drop_call(Some(runtime));
                }
            }
            // This is where tokio asks the system what has happened.
            runtime.block_on(tokio::task::yield_now());
            if self.woken.ids().now.is_empty() {
                break;
            }
        }
        let mut ids = self.woken.ids();
        ids.taken_by = None;
        let WokenIds { now, next_time, .. } = &mut *ids;
        if !next_time.is_empty() {
            now.append(next_time);
            self.woken.is_there_one.notify_one();
        }
        result
    }

    fn take_due(&mut self, due: &mut Vec<EndedWait>) -> io::Result<()> {
        if self.timers.is_empty() {
            return Ok(());
        }
        while let Some(timer) = self.timers.peek_mut()
            && timer.time() <= self.now
        {
            match due.try_reserve(1) {
                Ok(()) => due.push(PeekMut::pop(timer).waited),
                Err(error) if due.is_empty() => return Err(error.into()),
                Err(_) => break,
            }
        }
        Ok(())
    }

    /// Drops all turns and waits of these coroutines, and gives each reference to `release`. As for [`Self::end`], what a call has given to another thread goes on.
    pub fn drop_waits(
        &mut self,
        is_dropped: impl Fn(Coroutine) -> bool,
        mut release: impl FnMut(c_int),
    ) {
        self.turns.retain(|turn| {
            let stays = !is_dropped(turn.coroutine);
            if !stays {
                release(turn.reference);
            }
            stays
        });
        self.timers.retain(|timer| {
            let stays = !is_dropped(timer.waited.coroutine);
            if !stays {
                release(timer.waited.reference);
            }
            stays
        });
        let dropped_calls = (self.calls).extract_if(|_, waiting| is_dropped(waiting.coroutine));
        for (_, waiting) in dropped_calls {
            let reference = waiting.reference;
            waiting.drop_call(self.runtime.as_ref());
            release(reference);
        }
    }

    /// Drops everything, and gives each reference to `release`. Work that a call has given to another thread goes on there, because
    /// nothing can stop it.
    pub fn end(self, mut release: impl FnMut(c_int)) {
        for turn in self.turns {
            release(turn.reference);
        }
        for timer in self.timers {
            release(timer.waited.into_reference());
        }
        for waiting in self.calls.into_values() {
            let reference = waiting.reference;
            waiting.drop_call(self.runtime.as_ref());
            release(reference);
        }
        if let Some(runtime) = self.runtime {
            runtime.shutdown_background();
        }
    }
}

/// Makes the runtime when it is first needed. That fails on a thread of tokio.
fn runtime_or_start(runtime: &mut Option<LocalRuntime>) -> io::Result<&LocalRuntime> {
    if runtime.is_none() {
        // Tokio would panic if this thread is already running something of another runtime. `Handle::try_current` only tells whether one is
        // around, so this also refuses the threads of `spawn_blocking`.
        if Handle::try_current().is_ok() {
            return Err(io::Error::other(
                "the program runs this script inside async code; give it a thread of its own",
            ));
        }
        let new = Builder::new_current_thread()
            .enable_all()
            .build_local(LocalOptions::default())?;
        *runtime = Some(new);
    }
    Ok(runtime.as_ref().expect("it was just made"))
}

#[cfg(test)]
mod tests {
    use std::{ptr, time::Duration};

    use super::*;

    fn turn(reference: c_int) -> Turn {
        Turn {
            coroutine: ptr::null_mut(),
            reference,
            resume_with: ResumeWith::Values(0),
            kept: None,
        }
    }

    fn waited(reference: c_int) -> EndedWait {
        EndedWait {
            coroutine: ptr::null_mut(),
            reference,
            result: WaitResult::Values(0),
        }
    }

    #[test]
    fn times_come_in_order() {
        let mut schedule = Schedule::default();
        let start = Instant::now()
            .checked_sub(Duration::from_millis(3))
            .unwrap();
        for (reference, milliseconds) in [(1, 3), (2, 2), (3, 2), (4, 1)] {
            let time = start + Duration::from_millis(milliseconds);
            schedule.add_at(time, waited(reference));
        }
        let ready = schedule.take_ended_waits(None, None).unwrap();
        let order: Vec<_> = ready.iter().map(|waited| waited.reference).collect();
        assert_eq!(order, [4, 2, 3, 1]);
        assert!(schedule.is_empty());
    }

    #[test]
    fn a_wait_for_a_time_ends_then() {
        let mut schedule = Schedule::default();
        schedule.add_at(Instant::now() + Duration::from_millis(5), waited(1));
        assert_eq!(schedule.take_ended_waits(None, None).unwrap().len(), 1);
    }

    #[test]
    fn the_end_gives_every_reference() {
        let mut schedule = Schedule::default();
        schedule.add(turn(1));
        schedule.add(turn(2));
        schedule.add_at(Instant::now() + Duration::from_secs(60), waited(3));
        for reference in [4, 5] {
            schedule.add_after(Box::pin(std::future::pending()), ptr::null_mut(), reference);
            assert!(schedule.take_ended_waits(None, None).unwrap().is_empty());
        }
        schedule.add_after(Box::pin(std::future::pending()), ptr::null_mut(), 6);
        let mut references = Vec::new();
        schedule.end(|reference| references.push(reference));
        references.sort_unstable();
        assert_eq!(references, [1, 2, 3, 4, 5, 6]);
    }
}
