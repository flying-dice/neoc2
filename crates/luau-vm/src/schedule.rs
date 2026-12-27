//! Which coroutine runs next. The loop in `tasks.rs` owns this, on the thread that runs the script, and nothing here
//! calls Luau. A finished call of an async Rust function reaches it only through a channel.
//!
//! As in Lute, this is a plain list: a coroutine can be in it any number of times, and nothing takes it out before its turn. Whoever gets a turn looks what
//! has become of the coroutine since.

use std::{
    cell::RefCell,
    cmp::{Ordering, Reverse},
    collections::{BinaryHeap, HashMap, TryReserveError, VecDeque, binary_heap::PeekMut},
    ffi::c_int,
    future::poll_fn,
    io,
    pin::Pin,
    rc::Rc,
    task::Poll,
    time::Instant,
};

use luau_sys::lua_State;
use tokio::{
    runtime::{Builder, Handle, LocalOptions, LocalRuntime},
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::AbortHandle,
    time::timeout_at,
};

use crate::{
    native::MOST_THREADS,
    state::{Returned, State},
    typed::drop_quietly,
    vm::Vm,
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
    /// Nothing until the call starts.
    started: Option<StartedCall>,
}

/// The task of the runtime and the schedule share the call. The runtime drops what is aborted only when the script waits, but at the end of a script the schedule can take
/// the call out and drop it at once. It has to: a call can borrow texts of Luau, so it must be gone before anything releases them.
struct StartedCall {
    call: Rc<RefCell<Option<Call>>>,
    task: AbortHandle,
}

impl StartedCall {
    fn start(call: Call, id: usize, background: &Background) -> Self {
        let call = Rc::new(RefCell::new(Some(call)));
        let sender = background.sender.clone();
        let running = call.clone();
        let task = background.runtime.spawn_local(async move {
            let finish = poll_fn(|context| match &mut *running.borrow_mut() {
                Some(call) => call.as_mut().poll(context),
                // Only until the runtime looks whether this was aborted.
                None => Poll::Pending,
            })
            .await;
            running.take();
            // It fails only when the script is over.
            let _ = sender.send((id, finish));
        });
        Self {
            call,
            task: task.abort_handle(),
        }
    }

    /// `background` is there whenever a call has started, and nothing ends it earlier.
    fn cancel(self, background: Option<&Background>) {
        self.task.abort();
        // What the call holds may need the runtime to be dropped.
        let _entered = background.map(|background| background.runtime.enter());
        drop_quietly(self.call.take());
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
    /// Those of `calls` that have not started.
    new_calls: Vec<(usize, Call)>,
    /// The last number that a timer or call got in this schedule.
    last_number: usize,
    /// Made when a script first needs it, and gone at its end.
    background: Option<Background>,
}

/// What waits beside the script: for times, and for the calls that have started. Those that have finished come out of the channel.
struct Background {
    runtime: LocalRuntime,
    sender: UnboundedSender<(usize, Finish)>,
    receiver: UnboundedReceiver<(usize, Finish)>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            now: Instant::now(),
            turns: VecDeque::new(),
            timers: BinaryHeap::new(),
            calls: HashMap::new(),
            new_calls: Vec::new(),
            last_number: 0,
            background: None,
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
        self.calls.try_reserve(1)?;
        self.new_calls.try_reserve(1)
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

    /// Resumes it once the call has finished. The call starts in the next [`Self::take_ended_waits`].
    pub fn add_after(&mut self, call: Call, coroutine: Coroutine, reference: c_int) {
        let id = self.next_number();
        self.new_calls.push((id, call));
        let waiting = WaitingCall {
            coroutine,
            reference,
            started: None,
        };
        self.calls.insert(id, waiting);
    }

    fn next_number(&mut self) -> usize {
        self.last_number += 1;
        self.last_number
    }

    fn start_new_calls(&mut self) -> io::Result<()> {
        if self.new_calls.is_empty() {
            return Ok(());
        }
        let background = background_or_start(&mut self.background)?;
        for (id, call) in self.new_calls.drain(..) {
            let started = StartedCall::start(call, id, background);
            let waiting = self.calls.get_mut(&id);
            waiting.expect("each new call waits").started = Some(started);
        }
        Ok(())
    }

    pub fn next(&mut self) -> Option<Turn> {
        self.turns.pop_front()
    }

    /// Starts new calls, lets all go on, and returns those whose time has come or whose call has finished. If nothing has its turn, this waits for
    /// the next of them, but not after `end`. Where there is no memory to return all, the rest stays for the next time. It is an error only if there is none for a single one.
    pub fn take_ended_waits(&mut self, end: Option<Instant>) -> io::Result<Vec<EndedWait>> {
        self.now = Instant::now();
        self.start_new_calls()?;
        let mut ready = Vec::new();
        self.take_due(&mut ready)?;
        if !self.turns.is_empty() || !ready.is_empty() {
            if let Some(background) = &mut self.background
                && background.runtime.metrics().num_alive_tasks() > 0
            {
                background.runtime.block_on(tokio::task::yield_now());
            }
        } else if !self.is_empty() {
            // For the one that ends this wait.
            ready.try_reserve(1)?;
            let next_time = self.timers.peek().map(Timer::time);
            let deadline = next_time.into_iter().chain(end).min().map(Into::into);
            let Background {
                runtime, receiver, ..
            } = background_or_start(&mut self.background)?;
            let finished = runtime.block_on(async {
                match deadline {
                    Some(deadline) => timeout_at(deadline, receiver.recv()).await.ok()?,
                    None => receiver.recv().await,
                }
            });
            self.now = Instant::now();
            match finished {
                Some(finished) => ready.push(self.accept(finished)),
                None => self.take_due(&mut ready)?,
            }
        }
        while let Some(background) = &mut self.background
            && ready.try_reserve(1).is_ok()
            && let Ok(finished) = background.receiver.try_recv()
        {
            ready.push(self.accept(finished));
        }
        Ok(ready)
    }

    fn accept(&mut self, (id, finish): (usize, Finish)) -> EndedWait {
        let waiting = self.calls.remove(&id);
        let waiting = waiting.expect("each call waits until it has finished");
        EndedWait {
            coroutine: waiting.coroutine,
            reference: waiting.reference,
            result: WaitResult::ResultOf(finish),
        }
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

    /// Drops everything, and gives each reference to `release`. Work that a call has given to another thread goes on there, because
    /// nothing can stop it.
    pub fn end(self, mut release: impl FnMut(c_int)) {
        for turn in self.turns {
            release(turn.reference);
        }
        for timer in self.timers {
            release(timer.waited.into_reference());
        }
        for (_, call) in self.new_calls {
            drop_quietly(call);
        }
        for waiting in self.calls.into_values() {
            if let Some(call) = waiting.started {
                call.cancel(self.background.as_ref());
            }
            release(waiting.reference);
        }
        if let Some(background) = self.background {
            background.runtime.shutdown_background();
        }
    }
}

/// Makes the runtime when it is first needed. That fails on a thread of tokio.
fn background_or_start(background: &mut Option<Background>) -> io::Result<&mut Background> {
    if background.is_none() {
        // Tokio would panic if this thread is already running something of another runtime. `Handle::try_current` only tells whether one is
        // around, so this also refuses the threads of `spawn_blocking`.
        if Handle::try_current().is_ok() {
            return Err(io::Error::other(
                "the program runs this script inside async code; give it a thread of its own",
            ));
        }
        let runtime = Builder::new_current_thread()
            .enable_all()
            // As many as tokio has by default for async functions, beside those for native modules.
            .max_blocking_threads(MOST_THREADS + 512)
            // A function has as much there as on the thread of the script.
            .thread_stack_size(Vm::STACK_SIZE)
            .build_local(LocalOptions::default())?;
        let (sender, receiver) = unbounded_channel();
        *background = Some(Background {
            runtime,
            sender,
            receiver,
        });
    }
    Ok(background.as_mut().expect("it was just made"))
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
        let ready = schedule.take_ended_waits(None).unwrap();
        let order: Vec<_> = ready.iter().map(|waited| waited.reference).collect();
        assert_eq!(order, [4, 2, 3, 1]);
        assert!(schedule.is_empty());
    }

    #[test]
    fn a_wait_for_a_time_ends_then() {
        let mut schedule = Schedule::default();
        schedule.add_at(Instant::now() + Duration::from_millis(5), waited(1));
        assert_eq!(schedule.take_ended_waits(None).unwrap().len(), 1);
    }

    #[test]
    fn the_end_gives_every_reference() {
        let mut schedule = Schedule::default();
        schedule.add(turn(1));
        schedule.add(turn(2));
        schedule.add_at(Instant::now() + Duration::from_secs(60), waited(3));
        for reference in [4, 5] {
            schedule.add_after(Box::pin(std::future::pending()), ptr::null_mut(), reference);
            assert!(schedule.take_ended_waits(None).unwrap().is_empty());
        }
        schedule.add_after(Box::pin(std::future::pending()), ptr::null_mut(), 6);
        let mut references = Vec::new();
        schedule.end(|reference| references.push(reference));
        references.sort_unstable();
        assert_eq!(references, [1, 2, 3, 4, 5, 6]);
    }
}
