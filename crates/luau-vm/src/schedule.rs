//! Which coroutine runs next. The loop in `tasks.rs` owns this, on the thread that runs the script, and nothing here
//! calls Luau. A finished call of an async Rust function reaches it only through a channel.

use std::{
    any::Any,
    collections::{BTreeMap, HashMap, VecDeque},
    ffi::c_int,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::{Pin, pin},
    time::Instant,
};

use luau_sys::lua_State;
use tokio::{
    runtime::{Builder, LocalOptions, LocalRuntime},
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::AbortHandle,
    time::timeout_at,
};

use crate::state::{Returned, State};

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

/// Gives the script what an async Rust function returned, or raises its error.
pub(crate) type Finish = Box<dyn for<'call> FnOnce(State<'call>) -> Returned<'call>>;
/// A call of an async Rust function.
pub(crate) type Call = Pin<Box<dyn Future<Output = Finish>>>;
pub(crate) type Panic = Box<dyn Any + Send>;

struct Entry {
    /// No two entries have the same, so what belongs to one that is gone is never taken for another's.
    number: u64,
    anchor: Anchor,
    resumed: Resumed,
}

/// When a coroutine is resumed.
enum Resumed {
    InTurn,
    At(Instant),
    AfterCall(AbortHandle),
    WithResult(Finish),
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
    /// The first runs first. An entry that is gone may still have its number in here.
    in_turn: VecDeque<(Coroutine, u64)>,
    /// Of two for the same moment, the one that was scheduled first comes first.
    timers: BTreeMap<(Instant, u64), Coroutine>,
    /// Made when a script first needs it, and gone at its end.
    calls: Option<Calls>,
}

/// The async Rust functions that are running.
struct Calls {
    runtime: LocalRuntime,
    sender: UnboundedSender<Finished>,
    finished: UnboundedReceiver<Finished>,
}

struct Finished {
    coroutine: Coroutine,
    number: u64,
    finish: Finish,
}

impl Schedule {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, coroutine: Coroutine) -> bool {
        self.entries.contains_key(&coroutine)
    }

    /// Resumes it after those that already have their turn. It must not be scheduled yet, as for the next two.
    pub fn add(&mut self, coroutine: Coroutine, anchor: Anchor) {
        let number = self.next_number();
        self.insert(number, coroutine, anchor, Resumed::InTurn);
        self.in_turn.push_back((coroutine, number));
    }

    pub fn add_at(&mut self, time: Instant, coroutine: Coroutine, anchor: Anchor) {
        let number = self.next_number();
        self.insert(number, coroutine, anchor, Resumed::At(time));
        self.timers.insert((time, number), coroutine);
    }

    /// Resumes it once the call has finished. The call starts when the script waits.
    pub fn add_after(
        &mut self,
        call: Call,
        coroutine: Coroutine,
        anchor: Anchor,
    ) -> io::Result<()> {
        let number = self.next_number();
        let calls = self.calls()?;
        let sender = calls.sender.clone();
        let task = calls.runtime.spawn_local(async move {
            let finish = call.await;
            // It fails only when the script is over.
            let _ = sender.send(Finished {
                coroutine,
                number,
                finish,
            });
        });
        let resumed = Resumed::AfterCall(task.abort_handle());
        self.insert(number, coroutine, anchor, resumed);
        Ok(())
    }

    fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    fn insert(&mut self, number: u64, coroutine: Coroutine, anchor: Anchor, resumed: Resumed) {
        let entry = Entry {
            number,
            anchor,
            resumed,
        };
        let before = self.entries.insert(coroutine, entry);
        debug_assert!(before.is_none(), "a coroutine is scheduled twice");
    }

    /// Takes a coroutine out. If it waits for a call, the call is dropped the next time that the script waits.
    pub fn remove(&mut self, coroutine: Coroutine) -> Option<Anchor> {
        let entry = self.entries.remove(&coroutine)?;
        match entry.resumed {
            Resumed::At(time) => {
                self.timers.remove(&(time, entry.number));
            }
            Resumed::AfterCall(call) => call.abort(),
            Resumed::InTurn | Resumed::WithResult(_) => {}
        }
        Some(entry.anchor)
    }

    /// The coroutines that are scheduled, in the order in which that happened.
    pub fn coroutines(&self) -> Vec<Coroutine> {
        let mut entries: Vec<_> = self.entries.iter().collect();
        entries.sort_by_key(|(_, entry)| entry.number);
        entries
            .into_iter()
            .map(|(coroutine, _)| *coroutine)
            .collect()
    }

    /// The coroutine that the script waits for next, if that is one with a time.
    pub fn next_timer(&self) -> Option<Coroutine> {
        if !self.in_turn.is_empty() {
            return None;
        }
        self.timers
            .first_key_value()
            .map(|(_, coroutine)| *coroutine)
    }

    /// How often to ask for the [`next`](Self::next) turn before calls get theirs. What comes up meanwhile is for the next round.
    pub fn turns_in_round(&self) -> usize {
        self.in_turn.len()
    }

    /// Nothing if the coroutine was taken out since it got its turn.
    pub fn next(&mut self) -> Option<Turn> {
        self.wake_due();
        let (coroutine, number) = self.in_turn.pop_front()?;
        if self.entries.get(&coroutine)?.number != number {
            return None;
        }
        let entry = self.entries.remove(&coroutine)?;
        let finish = match entry.resumed {
            Resumed::WithResult(finish) => Some(finish),
            _ => None,
        };
        Some(Turn {
            coroutine,
            anchor: entry.anchor,
            finish,
        })
    }

    /// Lets calls go on, and waits for the next event if no coroutine has its turn.
    pub fn let_calls_run(&mut self) -> io::Result<()> {
        self.wake_due();
        if !self.in_turn.is_empty() {
            if let Some(calls) = &mut self.calls
                && calls.runtime.metrics().num_alive_tasks() > 0
            {
                calls.runtime.block_on(tokio::task::yield_now());
            }
        } else if !self.entries.is_empty() {
            let deadline = self
                .timers
                .first_key_value()
                .map(|((time, _), _)| (*time).into());
            let Calls {
                runtime, finished, ..
            } = self.calls()?;
            let finished = runtime.block_on(async {
                match deadline {
                    Some(deadline) => timeout_at(deadline, finished.recv()).await.ok()?,
                    None => finished.recv().await,
                }
            });
            if let Some(finished) = finished {
                self.accept(finished);
            }
        }
        while let Some(calls) = &mut self.calls
            && let Ok(finished) = calls.finished.try_recv()
        {
            self.accept(finished);
        }
        Ok(())
    }

    fn accept(&mut self, finished: Finished) {
        let entry = self.entries.get_mut(&finished.coroutine);
        // The coroutine may be gone, or wait for something else by now.
        if let Some(entry) = entry.filter(|entry| entry.number == finished.number) {
            entry.resumed = Resumed::WithResult(finished.finish);
            self.in_turn
                .push_back((finished.coroutine, finished.number));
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
            let ((_, number), coroutine) = timer.remove_entry();
            self.in_turn.push_back((coroutine, number));
        }
    }

    fn calls(&mut self) -> io::Result<&mut Calls> {
        if self.calls.is_none() {
            let runtime = Builder::new_current_thread()
                .enable_all()
                .build_local(LocalOptions::default())?;
            // Tokio panics if this thread is already running something of another runtime, and has no way to ask.
            if catch_unwind(AssertUnwindSafe(|| runtime.block_on(async {}))).is_err() {
                runtime.shutdown_background();
                return Err(io::Error::other(
                    "the program runs this script inside async code; use `tokio::task::spawn_blocking` or a thread",
                ));
            }
            let (sender, finished) = unbounded_channel();
            self.calls = Some(Calls {
                runtime,
                sender,
                finished,
            });
        }
        Ok(self.calls.as_mut().expect("it was just made"))
    }

    /// Drops all calls. Work that one has given to another thread goes on there, because nothing can stop it.
    /// Expects that all coroutines were taken out.
    pub fn end(&mut self) {
        self.in_turn.clear();
        if let Some(calls) = self.calls.take() {
            calls.runtime.shutdown_background();
        }
    }
}

/// Runs a future to its end, or to its panic.
pub(crate) async fn catch_panic<T>(future: impl Future<Output = T>) -> Result<T, Panic> {
    let mut future = pin!(future);
    std::future::poll_fn(|context| {
        // Unwind safe: after a panic, the future is only dropped.
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(context))) {
            Ok(poll) => poll.map(Ok),
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    })
    .await
}
