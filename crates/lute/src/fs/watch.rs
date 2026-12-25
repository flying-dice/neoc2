//! Watches files and folders for changes.

use std::{cell::RefCell, rc::Rc};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind};
use tokio::sync::{Mutex, mpsc};

use super::path_of;
use crate::{
    error::Error,
    handles::{Handles, new_handle},
    os_text,
};

/// So many wait for the script. As in the system's own queue, what comes then is lost.
const WAITING_CHANGES: usize = 4096;

struct Watch {
    changes: Rc<Mutex<mpsc::Receiver<Change>>>,
    /// Without it, nothing more comes.
    _watcher: RecommendedWatcher,
}

/// What it is, and the name of the file.
type Change = (&'static str, Vec<u8>);

thread_local! {
    static WATCHES: RefCell<Handles<Watch>> = const { RefCell::new(Handles::new()) };
}

/// Watches a file, or what is directly in a folder. Gives a handle for [`next_change`].
pub fn start(path: &[u8]) -> Result<usize, Error> {
    let path = path_of(path)?;
    let failed = |error| Error::Watching {
        path: path.to_owned(),
        error,
    };
    let handle = new_handle()?;
    let (sender, changes) = mpsc::channel(WAITING_CHANGES);
    let mut watcher = notify::recommended_watcher(move |event| {
        for change in changes_of(event) {
            let _ = sender.try_send(change);
        }
    })
    .map_err(failed)?;
    watcher
        .watch(path, RecursiveMode::NonRecursive)
        .map_err(failed)?;
    let watch = Watch {
        changes: Rc::new(Mutex::new(changes)),
        _watcher: watcher,
    };
    WATCHES.with_borrow_mut(|watches| watches.keep(handle, watch));
    Ok(handle)
}

fn changes_of(event: notify::Result<notify::Event>) -> Vec<Change> {
    // What went wrong is about files that nobody can see now either.
    let Ok(event) = event else {
        return Vec::new();
    };
    let kind = match event.kind {
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => {
            "rename"
        }
        EventKind::Modify(_) => "change",
        _ => return Vec::new(),
    };
    let names = event.paths.iter().filter_map(|path| path.file_name());
    names
        .filter_map(|name| Some((kind, os_text::into_bytes(name.to_owned()).ok()?)))
        .collect()
}

/// Waits for the next change, and gives what it is and the name of the file: `rename` if a file has come or gone, or has
/// another name, `change` if something else is new about it, and `end` after [`stop`].
pub async fn next_change(watch: usize) -> Result<(String, Vec<u8>), Error> {
    let changes =
        WATCHES.with_borrow(|watches| watches.get(watch).map(|watch| watch.changes.clone()));
    let change = match changes {
        Some(changes) => changes.lock().await.recv().await,
        None => None,
    };
    let (kind, name) = change.unwrap_or(("end", Vec::new()));
    Ok((kind.to_owned(), name))
}

/// Whether it was still going on.
pub fn stop(watch: usize) -> bool {
    let watch = WATCHES.with_borrow_mut(|watches| watches.remove(watch));
    watch.is_some()
}
