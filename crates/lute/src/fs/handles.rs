//! The open files. A script has a number for each, because the bindgen gives it no objects yet.
//!
//! They belong to a thread, because `neoc` gives each VM a thread of its own, which ends with it. So no script gets at the
//! files of another VM, and nothing stays open after one.

use std::{cell::RefCell, collections::BTreeMap, fs::File, rc::Rc};

use crate::{error::Error, handles};

thread_local! {
    static OPEN_FILES: RefCell<BTreeMap<usize, Rc<File>>> = RefCell::default();
}

/// Keeps the file that `open` opens, which it does not do if there is no number left for it.
pub fn open_and_keep(open: impl FnOnce() -> Result<File, Error>) -> Result<usize, Error> {
    let handle = handles::next_number()?;
    let file = Rc::new(open()?);
    OPEN_FILES.with_borrow_mut(|open_files| open_files.insert(handle, file));
    Ok(handle)
}

/// It stays open while somebody uses it, also if a script closes it.
pub fn get(handle: usize) -> Result<Rc<File>, Error> {
    let file = OPEN_FILES.with_borrow(|open_files| open_files.get(&handle).cloned());
    file.ok_or(Error::Closed)
}

/// For when a script has ended. The end of the first thread is too late: before that, `neoc` waits for other VMs, and one of them can be reading from a pipe that is open
/// here. The threads of other VMs need no such call.
pub fn close_all() {
    drop(OPEN_FILES.take());
}

pub fn remove(handle: usize) -> Result<(), Error> {
    let file = OPEN_FILES.with_borrow_mut(|open_files| open_files.remove(&handle));
    file.map(drop).ok_or(Error::Closed)
}
