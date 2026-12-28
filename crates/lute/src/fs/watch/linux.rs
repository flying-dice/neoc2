use std::{
    collections::BTreeMap,
    io,
    mem::MaybeUninit,
    os::fd::{AsFd, OwnedFd},
    path::Path,
    sync::{Arc, Mutex, Weak},
    thread,
};

use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    io::Errno,
    pipe::{PipeFlags, pipe_with},
};

use super::{Change, Happened, Queue, lock};

/// Linux allows a user few of its `inotify` instances, often 128 for all programs together. So all watchers share one, as in Lute.
pub(super) static SHARED: Mutex<Weak<Shared>> = Mutex::new(Weak::new());

pub(super) struct Shared {
    events: Arc<OwnedFd>,
    pub(super) followers: Arc<Mutex<Followers>>,
    /// The end of a pipe that nothing is written to. Once it is dropped, the thread that waits for changes ends.
    _source: OwnedFd,
}

/// Who wants to know of the changes. By the system's number for a path, which is the same for all that watch it.
#[derive(Default)]
pub(super) struct Followers {
    paths: BTreeMap<i32, Followed>,
    /// The thread has ended.
    has_failed: bool,
}

struct Followed {
    own_name: Vec<u8>,
    /// By the number of the watcher, so the first one comes first, as in libuv.
    watchers: BTreeMap<usize, Arc<Queue>>,
}

pub struct Source {
    shared: Arc<Shared>,
    path: i32,
    watcher: usize,
}

impl Source {
    pub fn of(path: &Path, watcher: usize, queue: Arc<Queue>) -> io::Result<Self> {
        // The same as in libuv.
        let changes = WatchFlags::ATTRIB
            | WatchFlags::CREATE
            | WatchFlags::MODIFY
            | WatchFlags::DELETE
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO;
        let shared = Shared::get()?;
        // The thread waits for this too, so it knows the path before it tells of its first change.
        let mut followers = lock(&shared.followers);
        let place = inotify::add_watch(&shared.events, path, changes)?;
        let followed = followers.paths.entry(place).or_insert_with(|| {
            let path = path.as_os_str().as_encoded_bytes();
            let own_name = path.rsplit(|&byte| byte == b'/').next();
            Followed {
                own_name: own_name.unwrap_or_default().to_owned(),
                watchers: BTreeMap::new(),
            }
        });
        followed.watchers.insert(watcher, queue);
        drop(followers);
        Ok(Self {
            shared,
            path: place,
            watcher,
        })
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let mut followers = lock(&self.shared.followers);
        let Some(followed) = followers.paths.get_mut(&self.path) else {
            return;
        };
        followed.watchers.remove(&self.watcher);
        if followed.watchers.is_empty() {
            followers.paths.remove(&self.path);
            // An error if the system has stopped by itself, because the path is gone.
            let _ = inotify::remove_watch(&self.shared.events, self.path);
        }
    }
}

impl Shared {
    /// The one that is in use, or else a new one.
    fn get() -> io::Result<Arc<Self>> {
        let mut current = lock(&SHARED);
        if let Some(shared) = current.upgrade()
            && !lock(&shared.followers).has_failed
        {
            return Ok(shared);
        }
        let events = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let (is_dropped, source) = pipe_with(PipeFlags::CLOEXEC)?;
        let shared = Arc::new(Self {
            events: Arc::new(events),
            followers: Arc::default(),
            _source: source,
        });
        let (events, followers) = (shared.events.clone(), shared.followers.clone());
        // Not one of tokio's, which the end of the program would wait for.
        thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || tell_all(&events, &is_dropped, &followers))?;
        *current = Arc::downgrade(&shared);
        Ok(shared)
    }
}

fn tell_all(events: &OwnedFd, is_dropped: &OwnedFd, followers: &Mutex<Followers>) {
    let error = loop {
        match wait(events, is_dropped) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => break error,
        }
        if let Err(error) = read_all(events, followers) {
            break error;
        }
    };
    let mut followers = lock(followers);
    followers.has_failed = true;
    for queue in (followers.paths.values()).flat_map(|path| path.watchers.values()) {
        queue.fail(error.into());
    }
    followers.paths.clear();
}

/// Whether something has changed. If not, nobody wants to know any more.
fn wait(events: &OwnedFd, is_dropped: &OwnedFd) -> Result<bool, Errno> {
    let of = |file| PollFd::from_borrowed_fd(file, PollFlags::IN);
    let mut files = [of(events.as_fd()), of(is_dropped.as_fd())];
    while let Err(error) = poll(&mut files, None) {
        if error != Errno::INTR {
            return Err(error);
        }
    }
    Ok(files[1].revents().is_empty())
}

/// Tells of all changes that there are by now.
fn read_all(events: &OwnedFd, followers: &Mutex<Followers>) -> Result<(), Errno> {
    let mut buffer = [MaybeUninit::uninit(); 4096];
    let mut reader = inotify::Reader::new(events, &mut buffer);
    let mut changes = Vec::new();
    // Not for ever, if changes come faster than this reads them. The system gives several at once, which are lost with the reader.
    while changes.len() < 1000 || !reader.is_buffer_empty() {
        let event = match reader.next() {
            Ok(event) => event,
            Err(Errno::AGAIN) => break,
            Err(Errno::INTR) => continue,
            Err(error) => return Err(error),
        };
        // Too much has happened at once, and nobody knows what is missing. libuv says nothing of it.
        if event.events().contains(ReadFlags::QUEUE_OVERFLOW) {
            continue;
        }
        let name = event.file_name().map(|name| name.to_bytes().to_owned());
        changes.push((event.wd(), name, event.events()));
    }
    let followers = lock(followers);
    // Each thread hears of all of it at once.
    let mut told: Vec<(&Arc<Queue>, Vec<Happened>)> = Vec::new();
    for (path, name, happened) in changes {
        // Otherwise the last watcher of this path has just been closed.
        let Some(followed) = followers.paths.get(&path) else {
            continue;
        };
        let mut threads: Vec<(&Arc<Queue>, Vec<usize>)> = Vec::new();
        for (&watcher, queue) in &followed.watchers {
            of_queue(&mut threads, queue).push(watcher);
        }
        let content = ReadFlags::ATTRIB | ReadFlags::MODIFY;
        for (queue, watchers) in threads {
            of_queue(&mut told, queue).push(Happened {
                watchers,
                change: Change {
                    name: name.as_ref().unwrap_or(&followed.own_name).clone(),
                    is_content: happened.intersects(content),
                    // Anything else, as in libuv. So a folder in it that gets other permissions counts as renamed too, because the system also
                    // says that it is a folder.
                    is_name: !(happened - content).is_empty(),
                },
            });
        }
    }
    for (queue, happened) in told {
        queue.add(happened);
    }
    Ok(())
}

/// There are only as many as VMs that watch something.
fn of_queue<'all, 'queue, T>(
    all: &'all mut Vec<(&'queue Arc<Queue>, Vec<T>)>,
    queue: &'queue Arc<Queue>,
) -> &'all mut Vec<T> {
    let place = all.iter().position(|(other, _)| Arc::ptr_eq(other, queue));
    let place = place.unwrap_or_else(|| {
        all.push((queue, Vec::new()));
        all.len() - 1
    });
    &mut all[place].1
}
