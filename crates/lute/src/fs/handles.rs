//! The open files. A script has a number for each, because the bindgen gives it no objects yet.
//!
//! They belong to a thread, because `neoc` gives each VM a thread of its own, which ends with it. So no script gets at the
//! files of another VM, and nothing stays open after one.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    sync::Arc,
};

use crate::error::Error;
pub use crate::handles::next_number;

thread_local! {
    static OPEN_FILES: RefCell<BTreeMap<usize, Arc<File>>> = RefCell::default();
    /// Those that no script knows yet.
    static UNTAKEN: RefCell<BTreeSet<usize>> = RefCell::default();
}

pub fn keep(handle: usize, file: File) {
    UNTAKEN.with_borrow_mut(|untaken| untaken.insert(handle));
    OPEN_FILES.with_borrow_mut(|open_files| open_files.insert(handle, file.into()));
}

/// Whether it was among those that no script knows.
pub fn take(handle: usize) -> bool {
    UNTAKEN.with_borrow_mut(|untaken| untaken.remove(&handle))
}

pub fn close_if_untaken(handle: usize) {
    if take(handle) {
        drop(remove(handle));
    }
}

/// It stays open while somebody uses it, also if a script closes it.
pub fn get(handle: usize) -> Result<Arc<File>, Error> {
    let file = OPEN_FILES.with_borrow(|open_files| open_files.get(&handle).cloned());
    file.ok_or(Error::Closed)
}

/// For when a script has ended. The end of the first thread is too late: before that, `neoc` waits for other VMs, and one of them can be reading from a pipe that is open
/// here. The threads of other VMs need no such call.
pub fn close_all() {
    drop(OPEN_FILES.take());
}

/// The file is closed once the last one who has it drops it.
pub fn remove(handle: usize) -> Result<Arc<File>, Error> {
    let file = OPEN_FILES.with_borrow_mut(|open_files| open_files.remove(&handle));
    file.ok_or(Error::Closed)
}
