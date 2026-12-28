//! What changes in a folder, or in a file. As libuv, which Lute has it from, this asks each system in its own way.

#[cfg_attr(target_os = "linux", path = "watch/linux.rs")]
#[cfg_attr(windows, path = "watch/windows.rs")]
#[cfg_attr(not(any(target_os = "linux", windows)), path = "watch/other.rs")]
mod platform;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    future::poll_fn,
    io,
    marker::PhantomData,
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll, Waker},
};

use super::path_of;
use crate::{error::Error, handles::next_number};

/// While a script is busy, changes wait for it. More than these are lost, or they would take ever more memory. Linux keeps as many for Lute, and loses
/// the others too.
const MAX_WAITING: usize = 16384;
/// So many calls of a script are told at once, or a few more. Many changes for many watchers would take much memory otherwise.
const MOST_AT_ONCE: usize = 4096;

/// Watches a path until [`Self::close`] is called, or this is dropped.
pub struct Watcher {
    number: usize,
    queue: Arc<Queue>,
    source: Mutex<Option<platform::Source>>,
}

/// Makes watchers whose changes come together, in the order of the system. A script can have several, and must not hear that a file came to one folder
/// before it went from the other. What another group watches is not mixed in. It stays on its thread, as [`next_changes`] finds it only there.
pub struct WatchGroup {
    number: usize,
    queue: Arc<Queue>,
    on_one_thread: PhantomData<*const ()>,
}

/// What has happened to all that one group watches.
#[derive(Default)]
struct Queue(Mutex<Waiting>);

#[derive(Default)]
struct Waiting {
    open: BTreeSet<usize>,
    /// Those that [`next_changes`] has not told of yet.
    closed: Vec<usize>,
    happened: Vec<Happened>,
    /// What [`next_changes`] tells of now, in parts. As in Lute, a watcher that is closed meanwhile still hears of all of it.
    telling: VecDeque<Happened>,
    /// Those that were open when it began with that.
    open_then: BTreeSet<usize>,
    /// The system tells of nothing any more.
    problem: Option<io::Error>,
    /// Who waits in [`next_changes`].
    waker: Option<Waker>,
}

struct Happened {
    /// All that watch it, the first one first.
    watchers: Arc<Vec<usize>>,
    change: Change,
}

struct Change {
    /// In the folder, or of the file itself.
    name: Vec<u8>,
    /// Its content or something about it, such as who may read it.
    is_content: bool,
    /// It has come, has gone or has another name.
    is_name: bool,
}

thread_local! {
    /// Of each group that is there, by its number.
    static QUEUES: RefCell<BTreeMap<usize, Arc<Queue>>> = RefCell::default();
}

pub fn new_watch_group() -> Result<WatchGroup, Error> {
    let number = next_number()?;
    let queue = Arc::<Queue>::default();
    QUEUES.with_borrow_mut(|queues| queues.insert(number, queue.clone()));
    Ok(WatchGroup {
        number,
        queue,
        on_one_thread: PhantomData,
    })
}

impl WatchGroup {
    /// By which [`next_changes`] knows it.
    pub fn number(&self) -> usize {
        self.number
    }

    /// What is in a folder below this one does not count.
    pub fn watch(&self, path: &[u8]) -> Result<Watcher, Error> {
        watch(path, self.queue.clone())
    }
}

impl Drop for WatchGroup {
    fn drop(&mut self) {
        // The thread can be about to end.
        let _ = QUEUES.try_with(|queues| queues.borrow_mut().remove(&self.number));
    }
}

fn watch(path: &[u8], queue: Arc<Queue>) -> Result<Watcher, Error> {
    let path = path_of(path)?;
    let number = next_number()?;
    // First, as something can happen at once.
    queue.lock().open.insert(number);
    let source = platform::Source::of(&path, number, queue.clone());
    let source = source.map_err(|error| {
        queue.lock().open.remove(&number);
        Error::File(error)
    })?;
    Ok(Watcher {
        number,
        queue,
        source: Mutex::new(Some(source)),
    })
}

impl Watcher {
    /// By which [`next_changes`] names it.
    pub fn number(&self) -> usize {
        self.number
    }

    /// Nothing is told of it any more, also of what has happened before, but for the rest of what [`next_changes`] is telling in parts. Then this is `true`.
    pub fn close(&self) -> bool {
        let source = lock(&self.source).take();
        let was_open = source.is_some();
        // Its end can wait for a thread of the system that is about to add to the queue.
        drop(source);
        let mut waiting = self.queue.lock();
        if was_open {
            waiting.open.remove(&self.number);
            waiting.closed.push(self.number);
            waiting.wake();
        }
        !waiting.telling.is_empty() && waiting.open_then.contains(&self.number)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.close();
    }
}

/// Waits until something has changed for any watcher of the group with this number. Gives the number of the watcher for each change, as a text, then the names, and then what
/// happened: `change`, `rename`, or `change rename` for both. `closed` is the last one of a watcher, without a name. `None` if no watcher is left. Only
/// one call can wait at a time for a group. Nothing is lost if it is given up. If very much has happened, the next call gives the rest at once.
pub async fn next_changes(
    group: usize,
) -> Result<Option<((Vec<String>, Vec<Vec<u8>>), Vec<String>)>, Error> {
    let queue = QUEUES.with_borrow(|queues| queues.get(&group).cloned());
    let queue = queue.ok_or(Error::Closed)?;
    let found = poll_fn(|context| queue.poll(context)).await;
    found.map_err(Error::File)
}

type Found = ((Vec<String>, Vec<Vec<u8>>), Vec<String>);

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        lock(&self.0)
    }

    fn add(&self, happened: impl IntoIterator<Item = Happened>) {
        let mut waiting = self.lock();
        let room = MAX_WAITING - waiting.happened.len();
        waiting.happened.extend(happened.into_iter().take(room));
        waiting.wake();
    }

    #[cfg(target_os = "linux")]
    fn fail(&self, problem: io::Error) {
        let mut waiting = self.lock();
        waiting.problem = Some(problem);
        waiting.wake();
    }

    fn poll(&self, context: &mut Context<'_>) -> Poll<io::Result<Option<Found>>> {
        let mut waiting = self.lock();
        if let Some(problem) = waiting.problem.take() {
            return Poll::Ready(Err(problem));
        }
        let ((mut watchers, mut names), mut kinds) = Found::default();
        if waiting.telling.is_empty() && !waiting.happened.is_empty() {
            waiting.telling = mem::take(&mut waiting.happened).into();
            waiting.open_then = waiting.open.clone();
        }
        while watchers.len() < MOST_AT_ONCE
            && let Some(happened) = waiting.telling.pop_front()
        {
            let Happened {
                watchers: all,
                change,
            } = happened;
            let kind = match (change.is_content, change.is_name) {
                (true, true) => "change rename",
                (true, false) => "change",
                (false, _) => "rename",
            };
            for &watcher in all.iter() {
                if waiting.open_then.contains(&watcher) {
                    watchers.push(watcher.to_string());
                    names.push(change.name.clone());
                    kinds.push(kind.to_owned());
                }
            }
        }
        // Behind the last change, as there is only room if all are told.
        let room = MOST_AT_ONCE.saturating_sub(watchers.len());
        let count = room.min(waiting.closed.len());
        for watcher in waiting.closed.drain(..count) {
            watchers.push(watcher.to_string());
            names.push(Vec::new());
            kinds.push("closed".to_owned());
        }
        if !watchers.is_empty() {
            return Poll::Ready(Ok(Some(((watchers, names), kinds))));
        }
        if waiting.open.is_empty() {
            return Poll::Ready(Ok(None));
        }
        waiting.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

impl Waiting {
    fn wake(&mut self) {
        if let Some(waker) = self.waker.take() {
            waker.wake();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
