//! For macOS. Some of it differs from Lute, because `notify` tells of what FSEvents has found in another way than libuv:
//!
//! - FSEvents can say several things about a file at once, for example that it is new and was written to. Lute calls the script once, with `rename`. Here
//!   it is called for each of them.
//! - Lute asks kqueue about a file, and FSEvents only about a folder. Then writing over a part of the file is a `rename`. Here it is a `change`.

use std::{ffi::OsStr, io, path::Path, sync::Arc};

use notify::{
    Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind,
};

use super::{Change, Happened, Queue};
use crate::os_text;

/// The system tells of changes until this is dropped.
pub struct Source(#[expect(dead_code, reason = "it is there to be dropped")] RecommendedWatcher);

impl Source {
    pub fn of(path: &Path, watcher: usize, queue: Arc<Queue>) -> io::Result<Self> {
        // Otherwise the error for a path with nothing there depends on the system.
        path.metadata()?;
        let watchers = Arc::new(vec![watcher]);
        let tell = move |event: notify::Result<Event>| {
            // Lute says nothing of an error.
            let changes = event.iter().flat_map(changes_of);
            queue.add(changes.map(|change| Happened {
                watchers: watchers.clone(),
                change,
            }));
        };
        let mut source = RecommendedWatcher::new(tell, Config::default()).map_err(as_io)?;
        let watched = source.watch(path, RecursiveMode::NonRecursive);
        watched.map_err(as_io)?;
        Ok(Self(source))
    }
}

fn changes_of(event: &Event) -> Vec<Change> {
    let is_name = match event.kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            true
        }
        EventKind::Any | EventKind::Modify(_) | EventKind::Other => false,
        EventKind::Access(_) => return Vec::new(),
    };
    let names = event.paths.iter().filter_map(|path| path.file_name());
    let change = |name: &OsStr| Change {
        name: os_text::into_bytes(name.to_owned()),
        is_content: !is_name,
        is_name,
    };
    names.map(change).collect()
}

fn as_io(error: notify::Error) -> io::Error {
    match error.kind {
        notify::ErrorKind::Io(error) => error,
        notify::ErrorKind::PathNotFound => io::ErrorKind::NotFound.into(),
        _ => io::Error::other(error),
    }
}
