//! `notify` asks `ReadDirectoryChangesW`, as libuv does. This differs from Lute:
//!
//! - A short name of DOS, such as `PEARSA~1.TXT`, stays as the system tells it, and is not taken for the file with the long one.
//! - Of several watchers, one can hear of two changes before another hears of the first. The system tells each by itself, in Lute too, but here each also
//!   has a thread.
//! - That a file was only read is not told, nor that only the time of that has changed. `notify` does not ask the system for it, and has no option to.

use std::{
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use notify::{
    Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    event::{ModifyKind, RemoveKind},
};

use super::{Change, Happened, Queue};
use crate::os_text;

/// The system tells of changes until this is dropped.
pub struct Source(#[expect(dead_code, reason = "it is there to be dropped")] RecommendedWatcher);

/// What the script has given.
enum Watched {
    Folder(PathBuf),
    /// Its folder is watched. `notify` could do that too, but would only know the file by the same letters.
    File(OsString),
}

impl Source {
    pub fn of(path: &Path, watcher: usize, queue: Arc<Queue>) -> io::Result<Self> {
        let is_folder = path.metadata()?.is_dir();
        let (folder, watched) = match (path.parent(), path.file_name()) {
            (Some(folder), Some(name)) if !is_folder => {
                let is_here = folder.as_os_str().is_empty();
                let folder = if is_here { Path::new(".") } else { folder };
                (folder, Watched::File(name.to_owned()))
            }
            _ => (path, Watched::Folder(path.to_owned())),
        };
        let watchers = Arc::new(vec![watcher]);
        let tell = move |event: notify::Result<Event>| {
            // Lute says nothing of an error.
            let change = event.ok().and_then(|event| change_of(&event, &watched));
            queue.add(change.map(|change| Happened {
                watchers: watchers.clone(),
                change,
            }));
        };
        let mut source = RecommendedWatcher::new(tell, Config::default()).map_err(as_io)?;
        let is_watched = source.watch(folder, RecursiveMode::NonRecursive);
        is_watched.map_err(as_io)?;
        Ok(Self(source))
    }
}

fn change_of(event: &Event, watched: &Watched) -> Option<Change> {
    let is_name = match event.kind {
        // Too much has happened at once, and the system does not say what.
        _ if event.need_rescan() => {
            return Some(Change {
                name: Vec::new(),
                is_content: true,
                is_name: false,
            });
        }
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            true
        }
        EventKind::Modify(_) => false,
        EventKind::Any | EventKind::Other | EventKind::Access(_) => return None,
    };
    // Of something in the folder, `notify` does not know what it was.
    let is_folder_itself = event.kind == EventKind::Remove(RemoveKind::Folder);
    let name = event.paths.first()?.file_name();
    let name: &OsStr = match watched {
        Watched::Folder(path) if is_folder_itself => path.as_os_str(),
        Watched::Folder(_) => name?,
        Watched::File(file) => {
            // libuv compares with `_wcsnicmp`, which only knows the letters of ASCII as long as a program sets no language. Lute sets none.
            let is_it = !is_folder_itself && file.eq_ignore_ascii_case(name?);
            is_it.then_some(file)?
        }
    };
    Some(Change {
        name: os_text::into_bytes(name.to_owned()),
        is_content: !is_name,
        is_name,
    })
}

fn as_io(error: notify::Error) -> io::Error {
    match error.kind {
        notify::ErrorKind::Io(error) => error,
        notify::ErrorKind::PathNotFound => io::ErrorKind::NotFound.into(),
        _ => io::Error::other(error),
    }
}
