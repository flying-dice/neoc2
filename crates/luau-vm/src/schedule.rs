//! Which coroutine runs next. The loop in `tasks.rs` owns this, on the thread that runs the script, and nothing here
//! calls Luau. A finished call of an async Rust function reaches it only through a channel.

use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    ffi::c_int,
    future::poll_fn,
    io, mem,
    panic::{AssertUnwindSafe, catch_unwind},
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
    state::{Returned, State},
    typed::drop_panic,
    vm::Error,
};

/// Gives the script what an async Rust function returned, or raises its error.
pub(crate) type Finish = Box<dyn for<'call> FnOnce(State<'call>) -> Returned<'call>>;
/// A call of an async Rust function. It never panics: a script would wait for it for ever. `typed.rs` catches what the function does.
pub(crate) type Call = Pin<Box<dyn Future<Output = Finish>>>;

/// Only tells coroutines apart here. An [`Anchor`] keeps it valid.
pub(crate) type Coroutine = *mut lua_State;

/// Keeps a scheduled coroutine alive, and what to resume it with.
#[must_use = "Luau keeps what this refers to until it is released"]
#[derive(Clone, Copy)]
pub(crate) struct Anchor {
    /// In Luau's registry: the coroutine, or if it has arguments a table with it and them.
    pub reference: c_int,
    /// How many arguments there are. Luau does not count what is `nil` at the end of a table.
    pub arguments: c_int,
}

struct Entry {
    /// No two entries have the same, so what belongs to one that is gone is never taken for another's.
    entry_id: u64,
    anchor: Anchor,
    resume_when: ResumeWhen,
}

/// When a coroutine is resumed.
enum ResumeWhen {
    InTurn {
        /// The key in `turns`.
        turn: u64,
        /// If it waited for a call.
        finish: Option<Finish>,
    },
    At(Instant),
    /// Nothing if the call has not started.
    AfterCall(Option<StartedCall>),
}

/// The runtime would only drop a call that is aborted when the script waits. So the schedule has a part in it, and drops it at once.
/// The call can borrow what is on the stack of its coroutine.
struct StartedCall {
    call: Rc<RefCell<Option<Call>>>,
    task: AbortHandle,
}

impl StartedCall {
    fn start(call: Call, coroutine: Coroutine, entry_id: u64, background: &Background) -> Self {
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
            let _ = sender.send(Event::Finished(Finished {
                coroutine,
                entry_id,
                finish,
            }));
        });
        Self {
            call,
            task: task.abort_handle(),
        }
    }

    fn cancel(self, runtime: &LocalRuntime) {
        self.task.abort();
        // What the call holds may need it to be dropped.
        let _entered = runtime.enter();
        let call = self.call.take();
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(call))) {
            drop_panic(panic);
        }
    }
}

pub(crate) struct Turn {
    pub coroutine: Coroutine,
    pub anchor: Anchor,
    pub finish: Option<Finish>,
}

/// A coroutine is in here at most once.
#[derive(Default)]
pub(crate) struct Schedule {
    entries: HashMap<Coroutine, Entry>,
    last_number: u64,
    /// The first runs first.
    turns: BTreeMap<u64, Coroutine>,
    /// Of two for the same moment, the one that was scheduled first comes first.
    timers: BTreeMap<(Instant, u64), Coroutine>,
    /// The first error of what is [watched](Self::watch).
    watch_failure: Option<Error>,
    /// How many were added by something else since [`Self::count_new_and_sweep`] last looked.
    new_since_sweep: usize,
    /// The calls that have not started.
    new_calls: BTreeMap<u64, (Coroutine, Call)>,
    /// Made when a script first needs it, and gone at its end.
    background: Option<Background>,
}

/// The async Rust functions that are running, and the futures of [`Schedule::watch`].
struct Background {
    runtime: LocalRuntime,
    sender: UnboundedSender<Event>,
    receiver: UnboundedReceiver<Event>,
}

enum Event {
    Finished(Finished),
    WatchFailed(Error),
}

struct Finished {
    coroutine: Coroutine,
    entry_id: u64,
    finish: Finish,
}

impl Schedule {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, coroutine: Coroutine) -> bool {
        self.entries.contains_key(&coroutine)
    }

    /// Resumes it after those that already have their turn. It must not be scheduled yet.
    pub fn add(&mut self, coroutine: Coroutine, anchor: Anchor) {
        let number = self.next_number();
        self.turns.insert(number, coroutine);
        self.insert(
            number,
            coroutine,
            anchor,
            ResumeWhen::InTurn {
                turn: number,
                finish: None,
            },
        );
    }

    /// Resumes it at this time, or as soon after as it can. It must not be scheduled yet.
    pub fn add_at(&mut self, time: Instant, coroutine: Coroutine, anchor: Anchor) {
        let number = self.next_number();
        self.insert(number, coroutine, anchor, ResumeWhen::At(time));
        self.timers.insert((time, number), coroutine);
    }

    /// Resumes it once the call has finished. The call starts when the script waits. The coroutine must not be scheduled yet.
    pub fn add_after(&mut self, call: Call, coroutine: Coroutine, anchor: Anchor) {
        let number = self.next_number();
        self.new_calls.insert(number, (coroutine, call));
        self.insert(number, coroutine, anchor, ResumeWhen::AfterCall(None));
    }

    fn start_new_calls(&mut self) -> io::Result<()> {
        while let Some((entry_id, (coroutine, call))) = self.new_calls.pop_first() {
            let started =
                StartedCall::start(call, coroutine, entry_id, self.background_or_start()?);
            if let Some(entry) = self.entries.get_mut(&coroutine) {
                entry.resume_when = ResumeWhen::AfterCall(Some(started));
            }
        }
        Ok(())
    }

    /// Ends the script if this gives an error, but does not keep it from ending before.
    pub fn watch(
        &mut self,
        watch: impl Future<Output = Result<(), Error>> + 'static,
    ) -> io::Result<()> {
        let background = self.background_or_start()?;
        let sender = background.sender.clone();
        background.runtime.spawn_local(async move {
            if let Err(error) = watch.await {
                // It fails only when the script is over.
                let _ = sender.send(Event::WatchFailed(error));
            }
        });
        Ok(())
    }

    pub fn take_watch_failure(&mut self) -> Option<Error> {
        self.watch_failure.take()
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    fn insert(
        &mut self,
        entry_id: u64,
        coroutine: Coroutine,
        anchor: Anchor,
        resume_when: ResumeWhen,
    ) {
        let entry = Entry {
            entry_id,
            anchor,
            resume_when,
        };
        let before = self.entries.insert(coroutine, entry);
        debug_assert!(before.is_none(), "a coroutine is scheduled twice");
    }

    /// Takes a coroutine out. If it waits for a call, that is dropped at once.
    pub fn remove(&mut self, coroutine: Coroutine) -> Option<Anchor> {
        let entry = self.entries.remove(&coroutine)?;
        match entry.resume_when {
            ResumeWhen::At(time) => {
                self.timers.remove(&(time, entry.entry_id));
            }
            ResumeWhen::InTurn { turn, .. } => {
                self.turns.remove(&turn);
            }
            ResumeWhen::AfterCall(None) => {
                self.new_calls.remove(&entry.entry_id);
            }
            ResumeWhen::AfterCall(Some(call)) => {
                if let Some(background) = &self.background {
                    call.cancel(&background.runtime);
                }
            }
        }
        Some(entry.anchor)
    }

    /// Takes out the coroutines that have ended before their turn, because something else resumed them. Call it once for each one that did
    /// not add itself, because it counts these. Those that wait leave by themselves when they are resumed.
    ///
    /// It looks only when a third of those with a turn or a time can be new, so that the cost for each one stays the same.
    pub fn count_new_and_sweep(&mut self, has_ended: impl Fn(Coroutine) -> bool) -> Vec<Anchor> {
        const FEWEST: usize = 64;
        self.new_since_sweep += 1;
        // One that waits for a call cannot have ended.
        let count = self.turns.len() + self.timers.len();
        if self.new_since_sweep < FEWEST.max(count / 3) {
            return Vec::new();
        }
        self.new_since_sweep = 0;
        // Going through `entries` would take as long as for the most that it ever held.
        let ended: Vec<_> = self
            .turns
            .values()
            .chain(self.timers.values())
            .copied()
            .filter(|coroutine| has_ended(*coroutine))
            .collect();
        ended
            .into_iter()
            .filter_map(|coroutine| self.remove(coroutine))
            .collect()
    }

    /// The coroutine with the earliest time, if none has its turn. A call may still finish before that.
    pub fn next_timer(&self) -> Option<Coroutine> {
        if !self.turns.is_empty() {
            return None;
        }
        self.timers
            .first_key_value()
            .map(|(_, coroutine)| *coroutine)
    }

    /// The last turn that there is now. What comes up later is for the next round, so that calls go on in between.
    pub fn end_of_round(&self) -> Option<u64> {
        self.turns.last_key_value().map(|(turn, _)| *turn)
    }

    /// Takes out the coroutine that has its turn, if that is not after this one.
    pub fn next(&mut self, end_of_round: Option<u64>) -> Option<Turn> {
        let end_of_round = end_of_round?;
        let first = self.turns.first_entry()?;
        if *first.key() > end_of_round {
            return None;
        }
        let coroutine = first.remove();
        let entry = self.entries.remove(&coroutine)?;
        let finish = match entry.resume_when {
            ResumeWhen::InTurn { finish, .. } => finish,
            // It is in `turns` only while it has one.
            _ => {
                debug_assert!(false, "a coroutine without a turn gets one");
                None
            }
        };
        Some(Turn {
            coroutine,
            anchor: entry.anchor,
            finish,
        })
    }

    /// Lets calls go on, and gives those a turn whose time has come. If nothing has its turn then, this waits for the next event, but
    /// not after `end`.
    pub fn wait_for_turns(&mut self, end: Option<Instant>) -> io::Result<()> {
        self.start_new_calls()?;
        self.wake_due();
        if !self.turns.is_empty() {
            if let Some(background) = &mut self.background
                && background.runtime.metrics().num_alive_tasks() > 0
            {
                background.runtime.block_on(tokio::task::yield_now());
            }
        } else if !self.entries.is_empty() {
            let next_time = self.timers.first_key_value().map(|((time, _), _)| *time);
            let deadline = next_time.into_iter().chain(end).min().map(Into::into);
            let Background {
                runtime, receiver, ..
            } = self.background_or_start()?;
            let event = runtime.block_on(async {
                match deadline {
                    Some(deadline) => timeout_at(deadline, receiver.recv()).await.ok()?,
                    None => receiver.recv().await,
                }
            });
            match event {
                Some(event) => self.accept(event),
                None => self.wake_due(),
            }
        }
        while let Some(background) = &mut self.background
            && let Ok(event) = background.receiver.try_recv()
        {
            self.accept(event);
        }
        Ok(())
    }

    fn accept(&mut self, event: Event) {
        let finished = match event {
            Event::Finished(finished) => finished,
            Event::WatchFailed(error) => {
                self.watch_failure.get_or_insert(error);
                return;
            }
        };
        // The coroutine may be gone, or wait for something else by now.
        let entry = self.entries.get(&finished.coroutine);
        if entry.is_some_and(|entry| entry.entry_id == finished.entry_id) {
            self.give_turn(finished.coroutine, Some(finished.finish));
        }
    }

    fn wake_due(&mut self) {
        if self.timers.is_empty() {
            return;
        }
        let now = Instant::now();
        while let Some(timer) = self.timers.first_entry()
            && timer.key().0 <= now
        {
            let coroutine = timer.remove();
            self.give_turn(coroutine, None);
        }
    }

    fn give_turn(&mut self, coroutine: Coroutine, finish: Option<Finish>) {
        let turn = self.next_number();
        if let Some(entry) = self.entries.get_mut(&coroutine) {
            entry.resume_when = ResumeWhen::InTurn { turn, finish };
            self.turns.insert(turn, coroutine);
        }
    }

    /// Makes the runtime when it is first needed. That fails on a thread of tokio.
    fn background_or_start(&mut self) -> io::Result<&mut Background> {
        if self.background.is_none() {
            // Tokio would panic if this thread is already running something of another runtime. `Handle::try_current` only tells whether one is
            // around, so this also refuses the threads of `spawn_blocking`.
            if Handle::try_current().is_ok() {
                return Err(io::Error::other(
                    "the program runs this script inside async code; give it a thread of its own",
                ));
            }
            let runtime = Builder::new_current_thread()
                .enable_all()
                .build_local(LocalOptions::default())?;
            let (sender, receiver) = unbounded_channel();
            self.background = Some(Background {
                runtime,
                sender,
                receiver,
            });
        }
        Ok(self.background.as_mut().expect("it was just made"))
    }

    /// Drops everything, and gives what kept the coroutines alive. Work that a call has given to another thread goes on there, because
    /// nothing can stop it.
    pub fn end(&mut self) -> Vec<Anchor> {
        let coroutines: Vec<_> = self.entries.keys().copied().collect();
        let anchors: Vec<_> = coroutines
            .into_iter()
            .filter_map(|coroutine| self.remove(coroutine))
            .collect();
        let ended = mem::take(self);
        if let Some(background) = ended.background {
            background.runtime.shutdown_background();
        }
        anchors
    }
}

#[cfg(test)]
mod tests {
    use std::{ptr, time::Duration};

    use super::*;

    #[test]
    fn times_come_in_order() {
        let mut schedule = Schedule::default();
        let start = Instant::now()
            .checked_sub(Duration::from_millis(3))
            .unwrap();
        for (place, milliseconds) in [(1, 3), (2, 2), (3, 2), (4, 1)] {
            let anchor = Anchor {
                reference: 0,
                arguments: 0,
            };
            let time = start + Duration::from_millis(milliseconds);
            schedule.add_at(time, ptr::without_provenance_mut(place), anchor);
        }
        schedule.wait_for_turns(None).unwrap();
        let end = schedule.end_of_round();
        let order: Vec<_> = std::iter::from_fn(|| schedule.next(end))
            .map(|turn| turn.coroutine.addr())
            .collect();
        assert_eq!(order, [4, 2, 3, 1]);
    }

    #[test]
    fn who_waits_for_a_time_has_a_turn_then() {
        let mut schedule = Schedule::default();
        let anchor = Anchor {
            reference: 0,
            arguments: 0,
        };
        let time = Instant::now() + Duration::from_millis(5);
        schedule.add_at(time, ptr::null_mut(), anchor);
        schedule.wait_for_turns(None).unwrap();
        assert!(schedule.next(schedule.end_of_round()).is_some());
    }

    /// Otherwise a script that never waits could fill the memory with them.
    #[test]
    fn what_is_taken_out_leaves_nothing() {
        let mut schedule = Schedule::default();
        let coroutine = ptr::null_mut();
        let anchor = Anchor {
            reference: 0,
            arguments: 0,
        };
        let later = Instant::now() + Duration::from_secs(60);

        schedule.add(coroutine, anchor);
        assert!(schedule.remove(coroutine).is_some());
        schedule.add_at(later, coroutine, anchor);
        assert!(schedule.remove(coroutine).is_some());
        schedule.add_after(Box::pin(std::future::pending()), coroutine, anchor);
        assert!(schedule.remove(coroutine).is_some());

        assert!(schedule.is_empty());
        assert!(schedule.turns.is_empty());
        assert!(schedule.timers.is_empty());
        assert!(schedule.new_calls.is_empty());
    }
}
