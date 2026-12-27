use std::{ffi::OsStr, io, path::Path};

use notify::{
    Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind,
};

use super::{Change, Tell};
use crate::os_text;

/// The system tells of changes until this is dropped.
pub struct Source(#[expect(dead_code, reason = "it is there to be dropped")] RecommendedWatcher);

impl Source {
    pub fn of(path: &Path, tell: Tell) -> io::Result<Self> {
        // Otherwise the error for a path with nothing there depends on the system.
        path.metadata()?;
        let tell_all = move |event: notify::Result<Event>| {
            // Lost if too many wait already, or if the watcher is closed.
            let _ = tell.try_send(event.map(|event| changes_of(&event)).map_err(as_io));
        };
        let watcher = RecommendedWatcher::new(tell_all, Config::default());
        let mut watcher = watcher.map_err(as_io)?;
        let watched = watcher.watch(path, RecursiveMode::NonRecursive);
        watched.map_err(as_io)?;
        Ok(Self(watcher))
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
