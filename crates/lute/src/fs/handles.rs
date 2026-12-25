//! The open files. A script has a number for each, because the bindgen gives it no objects yet.
//!
//! They belong to a thread, because `neoc` gives each VM a thread of its own, which ends with it. So no script gets at the
//! files of another VM, and nothing stays open after one.

use std::{cell::RefCell, collections::BTreeMap, fs::File, rc::Rc};

use crate::error::Error;

#[derive(Default)]
struct OpenFiles {
    files: BTreeMap<usize, Rc<File>>,
    /// No number is used twice, so a script that keeps the one of a closed file never gets another file.
    last_handle: usize,
}

thread_local! {
    static OPEN_FILES: RefCell<OpenFiles> = RefCell::default();
}

/// Keeps the file that `open` opens, which it does not do if there is no number left for it.
pub fn open_and_keep(open: impl FnOnce() -> Result<File, Error>) -> Result<usize, Error> {
    OPEN_FILES.with_borrow_mut(|open_files| {
        let handle = open_files.last_handle.checked_add(1);
        let handle = handle.ok_or(Error::HandlesExhausted)?;
        open_files.files.insert(handle, Rc::new(open()?));
        open_files.last_handle = handle;
        Ok(handle)
    })
}

/// It stays open while somebody uses it, also if a script closes it.
pub fn get(handle: usize) -> Result<Rc<File>, Error> {
    let file = OPEN_FILES.with_borrow(|open_files| open_files.files.get(&handle).cloned());
    file.ok_or(Error::Closed)
}

pub fn remove(handle: usize) -> Result<(), Error> {
    let file = OPEN_FILES.with_borrow_mut(|open_files| open_files.files.remove(&handle));
    file.map(drop).ok_or(Error::Closed)
}
