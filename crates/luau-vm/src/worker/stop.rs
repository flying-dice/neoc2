//! How a script ends its workers, whatever these are doing.

use std::{
    ffi::c_int,
    ptr::NonNull,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
};

use luau_sys::*;

use crate::state::raise;

/// Ends the script of a VM from another thread, also if it never waits.
#[derive(Default)]
pub(crate) struct Stop {
    is_stopped: AtomicBool,
    /// Nothing before the VM is there and after it has gone.
    callbacks: Mutex<Option<Callbacks>>,
}

struct Callbacks(NonNull<lua_Callbacks>);

// SAFETY: only `Stop::stop` uses it on another thread, for the one field that Luau lets other threads set.
unsafe impl Send for Callbacks {}

pub(super) const STOPPED: &str = "the script that started this worker has ended";

impl Stop {
    pub fn stop(&self) {
        let callbacks = self.lock();
        self.is_stopped.store(true, Ordering::Relaxed);
        if let Some(callbacks) = &*callbacks {
            // SAFETY: the VM is there for as long as the lock is held.
            unsafe { interrupt(callbacks.0.as_ptr()) };
        }
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Option<Callbacks>> {
        self.callbacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }

    /// # Safety
    /// These must be of an open VM, or null. They must be replaced before it closes.
    pub unsafe fn set(&self, new: *mut lua_Callbacks) {
        let mut callbacks = self.lock();
        *callbacks = NonNull::new(new).map(Callbacks);
        if self.is_stopped() && !new.is_null() {
            // SAFETY: as above.
            unsafe { interrupt(new) };
        }
    }
}

/// Makes Luau raise an error wherever the script is, and again if it catches that.
///
/// # Safety
/// The callbacks must be of an open VM.
unsafe fn interrupt(callbacks: *mut lua_Callbacks) {
    unsafe extern "C-unwind" fn raise_stopped(l: *mut lua_State, garbage_collection: c_int) {
        // An error must not come in the middle of that.
        if garbage_collection < 0 {
            // SAFETY: Luau calls this in a call of the script.
            unsafe {
                luaL_checkstack(l, 2, c"error".as_ptr());
                raise(l, STOPPED)
            }
        }
    }
    // SAFETY: as above. The script reads the field at the same time, so this writes it in one piece. An `Option` of a function is as
    // large as a pointer.
    unsafe {
        let field = (&raw mut (*callbacks).interrupt).cast::<*mut ()>();
        AtomicPtr::from_ptr(field).store(raise_stopped as *mut (), Ordering::Relaxed);
    }
}
