//! What changes in a folder, or in a file. As libuv, which Lute has it from, this asks each system in its own way.

#[cfg_attr(target_os = "linux", path = "watch/linux.rs")]
#[cfg_attr(windows, path = "watch/windows.rs")]
#[cfg_attr(not(any(target_os = "linux", windows)), path = "watch/other.rs")]
mod platform;

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    future::poll_fn,
    io,
    marker::PhantomData,
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll, Waker},
};

use tokio::task::JoinHandle;

use super::path_of;
use crate::{
    error::Error,
    handles::next_number,
    order::{Kind, let_others_first},
    thread_bound::OnItsThread,
};

/// While a script is busy, changes wait for it. More than these are lost, or they would take ever more memory. Linux keeps as many for Lute, and loses
/// the others too.
const MAX_WAITING: usize = 16384;

/// Watches a path until [`Self::close`] is called, or this is dropped.
pub struct Watcher {
    number: usize,
    queue: Arc<Queue>,
    source: Mutex<Option<platform::Source>>,
}

/// Makes watchers whose changes come together, in the order of the system. A script can have several, and must not hear that a file came to one folder
/// before it went from the other. What another group watches is not mixed in. It stays on its thread, as [`has_changes`] finds it only there.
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
    happened: Vec<Happened>,
    /// So many of `happened` were there when the runtime last ran, before the turn of the script that runs now. [`take_changes`] gives only these.
    /// The others are for the next time, as in libuv.
    told: usize,
    /// `told` has become more since [`has_changes`] last ended. It has to say so even if [`take_changes`] was faster, as before the end of a watcher.
    is_untold: bool,
    /// The system tells of nothing any more.
    problem: Option<io::Error>,
    /// Who waits in [`has_changes`].
    waker: Option<Waker>,
    /// Runs [`Queue::follow`].
    follower: Option<JoinHandle<()>>,
    waker_of_follower: Option<Waker>,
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
    /// By which [`has_changes`] knows it.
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
        let follower = self.queue.lock().follower.take();
        if let Some(follower) = follower {
            follower.abort();
        }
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
    /// By which [`take_changes`] names it.
    pub fn number(&self) -> usize {
        self.number
    }

    /// The system tells it of nothing any more. [`take_changes`] still gives what has happened before.
    pub fn close(&self) {
        let source = lock(&self.source).take();
        if source.is_none() {
            return;
        }
        // Its end can wait for a thread of the system that is about to add to the queue.
        drop(source);
        let mut waiting = self.queue.lock();
        waiting.open.remove(&self.number);
        waiting.wake();
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.close();
    }
}

/// Waits until [`take_changes`] has something for the group with this number. `false` if no watcher is left. Only one call can wait at a time for a
/// group.
pub async fn has_changes(group: usize) -> Result<bool, Error> {
    let _on_its_thread = OnItsThread::new();
    let queue = queue_of(group)?;
    queue.clone().start_to_follow();
    let found = poll_fn(|context| queue.poll(context)).await;
    let_others_first(Kind::File).await;
    let mut waiting = queue.lock();
    waiting.told = waiting.happened.len();
    waiting.is_untold = false;
    found.map_err(Error::File)
}

/// All that had happened when the script's turn began, for a caller that at once finds out whom to tell. As in Lute, a watcher that is closed in this
/// turn still hears of it, so take these before closing one. [`has_changes`] says when there are some, also if they were taken meanwhile. Whoever never waits in it gets
/// none.
///
/// Many watchers of a path would make this long, so it has each list of them only once. The results are these lists, each with the numbers of its
/// watchers and a space between them, then for each change the place of its list, which counts from 1, then the names, and then what happened:
/// `change`, `rename`, or `change rename` for both.
#[expect(clippy::type_complexity, reason = "scripts get these as four results")]
pub fn take_changes(
    group: usize,
) -> Result<((Vec<String>, Vec<String>), (Vec<Vec<u8>>, Vec<String>)), Error> {
    let queue = queue_of(group)?;
    let mut waiting = queue.lock();
    let told = mem::take(&mut waiting.told);
    let happened: Vec<_> = waiting.happened.drain(..told).collect();
    drop(waiting);

    let mut lists = Vec::new();
    let mut places_of_lists = BTreeMap::new();
    let (mut places, mut names, mut kinds) = (Vec::new(), Vec::new(), Vec::new());
    for Happened { watchers, change } in &happened {
        let place = places_of_lists
            .entry(Arc::as_ptr(watchers))
            .or_insert_with(|| {
                let numbers: Vec<_> = watchers.iter().map(usize::to_string).collect();
                lists.push(numbers.join(" "));
                lists.len()
            });
        places.push(place.to_string());
        names.push(change.name.clone());
        let kind = match (change.is_content, change.is_name) {
            (true, true) => "change rename",
            (true, false) => "change",
            (false, _) => "rename",
        };
        kinds.push(kind.to_owned());
    }
    Ok(((lists, places), (names, kinds)))
}

fn queue_of(group: usize) -> Result<Arc<Queue>, Error> {
    let queue = QUEUES.with_borrow(|queues| queues.get(&group).cloned());
    queue.ok_or(Error::Closed)
}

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

    /// A task of its own, because a script that is told of some changes can have other turns before it waits in [`has_changes`] again. More can change
    /// in each of these.
    fn start_to_follow(self: Arc<Self>) {
        let mut waiting = self.lock();
        let runs = |follower: &JoinHandle<()>| !follower.is_finished();
        if !waiting.follower.as_ref().is_some_and(runs) {
            let queue = self.clone();
            waiting.follower = Some(tokio::spawn(poll_fn(move |context| queue.follow(context))));
        }
    }

    /// For as long as the group is there. Between two watchers there can be none, and nothing else would start this again before the second one closes.
    fn follow(&self, context: &mut Context<'_>) -> Poll<()> {
        let mut waiting = self.lock();
        if waiting.told < waiting.happened.len() {
            waiting.told = waiting.happened.len();
            waiting.is_untold = true;
            // It can wait already, although the changes are taken before it looks again.
            if let Some(waker) = waiting.waker.take() {
                waker.wake();
            }
        }
        waiting.waker_of_follower = Some(context.waker().clone());
        Poll::Pending
    }

    fn poll(&self, context: &mut Context<'_>) -> Poll<io::Result<bool>> {
        let mut waiting = self.lock();
        if let Some(problem) = waiting.problem.take() {
            return Poll::Ready(Err(problem));
        }
        if waiting.is_untold || !waiting.happened.is_empty() {
            return Poll::Ready(Ok(true));
        }
        if waiting.open.is_empty() {
            return Poll::Ready(Ok(false));
        }
        waiting.waker = Some(context.waker().clone());
        Poll::Pending
    }
}

impl Waiting {
    fn wake(&mut self) {
        for waker in [&mut self.waker, &mut self.waker_of_follower] {
            if let Some(waker) = waker.take() {
                waker.wake();
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
