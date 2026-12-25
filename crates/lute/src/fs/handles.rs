//! The open files. A script has a number for each, because the bindgen gives it no objects yet.

use std::{
    collections::BTreeMap,
    fs::File,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use crate::error::Error;

struct OpenFiles {
    files: BTreeMap<usize, Arc<File>>,
    /// No number is used twice, so a script that keeps the one of a closed file never gets another file.
    last_handle: usize,
}

static OPEN_FILES: Mutex<OpenFiles> = Mutex::new(OpenFiles {
    files: BTreeMap::new(),
    last_handle: 0,
});

pub fn add(file: File) -> usize {
    let mut open_files = lock();
    let handle = open_files.last_handle + 1;
    open_files.last_handle = handle;
    open_files.files.insert(handle, Arc::new(file));
    handle
}

/// It stays open while somebody uses it, also if another thread closes it.
pub fn get(handle: usize) -> Result<Arc<File>, Error> {
    lock().files.get(&handle).cloned().ok_or(Error::Closed)
}

pub fn remove(handle: usize) -> Result<(), Error> {
    let file = lock().files.remove(&handle);
    file.map(drop).ok_or(Error::Closed)
}

fn lock() -> MutexGuard<'static, OpenFiles> {
    // Nothing here panics halfway through a change.
    OPEN_FILES.lock().unwrap_or_else(PoisonError::into_inner)
}
