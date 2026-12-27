//! What changes in a folder, or in a file. As libuv, which Lute has it from, this asks each system in its own way.

#[cfg_attr(target_os = "linux", path = "watch/linux.rs")]
#[cfg_attr(not(target_os = "linux"), path = "watch/other.rs")]
mod platform;

use std::{cell::RefCell, collections::BTreeMap, io, sync::Arc};

use tokio::{
    select,
    sync::{
        Notify,
        mpsc::{Receiver, Sender, channel},
    },
};

use super::path_of;
use crate::{error::Error, handles::next_number};

/// While a script is busy, changes wait for it. More than these are lost, or they would take ever more memory. Linux keeps as many for Lute, and loses
/// the others too.
const MAX_WAITING: usize = 16384;

/// Watches a path until [`Self::close`] is called, or this is dropped.
pub struct Watcher {
    number: usize,
    is_closed: Arc<Notify>,
}

struct Changes {
    /// What has happened at once. After an error there is no more.
    found: Receiver<io::Result<Vec<Change>>>,
    _source: platform::Source,
}

type Tell = Sender<io::Result<Vec<Change>>>;

struct Watched {
    /// Nothing while [`next_changes`] waits.
    changes: Option<Changes>,
    is_closed: Arc<Notify>,
}

thread_local! {
    static WATCHED: RefCell<BTreeMap<usize, Watched>> = RefCell::default();
}

struct Change {
    /// In the folder, or of the file itself.
    name: Vec<u8>,
    /// Its content or something about it, such as who may read it.
    is_content: bool,
    /// It has come, has gone or has another name.
    is_name: bool,
}

/// What is in a folder below this one does not count.
pub fn watch(path: &[u8]) -> Result<Watcher, Error> {
    let (tell, found) = channel(MAX_WAITING);
    let source = platform::Source::of(&path_of(path)?, tell).map_err(Error::File)?;
    let changes = Changes {
        found,
        _source: source,
    };
    let number = next_number()?;
    let is_closed = Arc::new(Notify::new());
    let watched = Watched {
        changes: Some(changes),
        is_closed: is_closed.clone(),
    };
    WATCHED.with_borrow_mut(|all| all.insert(number, watched));
    Ok(Watcher { number, is_closed })
}

impl Watcher {
    /// For [`next_changes`].
    pub fn number(&self) -> usize {
        self.number
    }

    /// Ends the call of [`next_changes`] that waits, or the next one.
    pub fn close(&self) {
        self.is_closed.notify_one();
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.close();
    }
}

/// Waits until something has changed. Gives the names, and for each what happened to it: `change`, `rename`, or `change rename` for both. `None` once the
/// watcher is closed. Only one call can wait for a watcher, on the thread that has made it.
pub async fn next_changes(watcher: usize) -> Result<Option<(Vec<Vec<u8>>, Vec<String>)>, Error> {
    let take = |all: &mut BTreeMap<_, Watched>| {
        let watched = all.get_mut(&watcher)?;
        Some((watched.changes.take()?, watched.is_closed.clone()))
    };
    let (mut changes, is_closed) = WATCHED.with_borrow_mut(take).ok_or(Error::Closed)?;
    let found = select! {
        biased;
        () = is_closed.notified() => None,
        found = changes.found.recv() => found.transpose().map_err(Error::File)?,
    };
    WATCHED.with_borrow_mut(|all| match (&found, all.get_mut(&watcher)) {
        (Some(_), Some(watched)) => watched.changes = Some(changes),
        _ => _ = all.remove(&watcher),
    });
    let split = |change: Change| {
        let kind = match (change.is_content, change.is_name) {
            (true, true) => "change rename",
            (true, false) => "change",
            (false, _) => "rename",
        };
        (change.name, kind.to_owned())
    };
    Ok(found.map(|found| found.into_iter().map(split).unzip()))
}

#[cfg(test)]
mod tests;
