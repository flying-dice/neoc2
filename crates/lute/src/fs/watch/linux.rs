use std::{
    collections::BTreeMap,
    io,
    mem::MaybeUninit,
    os::fd::{AsFd, OwnedFd},
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    io::Errno,
};

use super::{Change, Happened, MAX_WAITING, Queue, lock};

/// Linux allows a user few of its `inotify` instances, often 128 for all programs together. So all watchers share one. As in Lute, it stays when nobody
/// watches any more: the system takes a while to end one, and a script that starts again and again would have too many.
pub(super) static SHARED: Mutex<Option<Arc<Shared>>> = Mutex::new(None);

pub(super) struct Shared {
    events: Arc<OwnedFd>,
    pub(super) followers: Arc<Mutex<Followers>>,
}

/// Who wants to know of the changes. By the system's number for a path, which is the same for all that watch it.
#[derive(Default)]
pub(super) struct Followers {
    paths: BTreeMap<i32, Followed>,
    /// The thread has ended.
    has_failed: bool,
}

#[derive(Default)]
struct Followed {
    /// By the number of the watcher, so the first one comes first, as in libuv.
    watchers: BTreeMap<usize, Arc<Queue>>,
    /// What each group calls the path itself, from its first watcher. Links can give a file several names.
    own_names: Vec<(Arc<Queue>, Vec<u8>)>,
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
        let is_new = |path: &Followed| path.own_name(&queue).is_none();
        if followers.paths.get(&place).is_some_and(is_new) {
            // Others watch it already, and what is waiting to be read has happened before this group does.
            // The thread finds the same error.
            let _ = read_all(&shared.events, &followers, MAX_WAITING);
        }
        let followed = followers.paths.entry(place).or_default();
        if followed.own_name(&queue).is_none() {
            let path = path.as_os_str().as_encoded_bytes();
            let own_name = path.rsplit(|&byte| byte == b'/').next();
            let own_name = own_name.unwrap_or_default().to_owned();
            followed.own_names.push((queue.clone(), own_name));
        }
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
        if let Some(queue) = followed.watchers.remove(&self.watcher) {
            let mut others = followed.watchers.values();
            if !others.any(|other| Arc::ptr_eq(other, &queue)) {
                let is_other = |(other, _): &(Arc<Queue>, _)| !Arc::ptr_eq(other, &queue);
                followed.own_names.retain(is_other);
            }
        }
        if followed.watchers.is_empty() {
            followers.paths.remove(&self.path);
            // An error if the system has stopped by itself, because the path is gone.
            let _ = inotify::remove_watch(&self.shared.events, self.path);
        }
    }
}

impl Followed {
    fn own_name(&self, queue: &Arc<Queue>) -> Option<&Vec<u8>> {
        let mut names = self.own_names.iter();
        let (_, name) = names.find(|(other, _)| Arc::ptr_eq(other, queue))?;
        Some(name)
    }
}

impl Shared {
    /// The one that is in use, or else a new one.
    fn get() -> io::Result<Arc<Self>> {
        let mut current = lock(&SHARED);
        if let Some(shared) = &*current
            && !lock(&shared.followers).has_failed
        {
            return Ok(shared.clone());
        }
        let events = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        let shared = Arc::new(Self {
            events: Arc::new(events),
            followers: Arc::default(),
        });
        let (events, followers) = (shared.events.clone(), shared.followers.clone());
        // Not one of tokio's, which the end of the program would wait for.
        thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || tell_all(&events, &followers))?;
        *current = Some(shared.clone());
        Ok(shared)
    }
}

fn tell_all(events: &OwnedFd, followers: &Mutex<Followers>) {
    let error = loop {
        if let Err(error) = wait(events).and_then(|()| read_all(events, &lock(followers), 1000)) {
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

/// Until something has changed.
fn wait(events: &OwnedFd) -> Result<(), Errno> {
    let mut file = [PollFd::from_borrowed_fd(events.as_fd(), PollFlags::IN)];
    loop {
        match poll(&mut file, None) {
            Err(Errno::INTR) => {}
            result => return result.map(drop),
        }
    }
}

/// Tells those who follow by now of all changes that there are. About `most` of them, as they can come faster than this reads them.
fn read_all(events: &OwnedFd, followers: &Followers, most: usize) -> Result<(), Errno> {
    let mut buffer = [MaybeUninit::uninit(); 4096];
    let mut reader = inotify::Reader::new(events, &mut buffer);
    let mut changes = Vec::new();
    // The system gives several at once, which are lost with the reader.
    while changes.len() < most || !reader.is_buffer_empty() {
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
            let name = name.as_ref().or_else(|| followed.own_name(queue));
            of_queue(&mut told, queue).push(Happened {
                watchers,
                change: Change {
                    name: name.cloned().unwrap_or_default(),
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

/// There are only as many as groups that watch something.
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
