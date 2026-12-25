//! How a script ends its workers, and the error of one ends the script, whatever these are doing. This needs no room in any budget, and waits for nothing.

use std::{
    ffi::c_int,
    ptr,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
};

use luau_sys::*;
use tokio::sync::Notify;

use crate::{limits::interrupt_of, state::raise, tasks::with_tasks};

/// Ends the script of a VM from another thread, also if it never waits.
#[derive(Default)]
pub(crate) struct Stop {
    is_stopped: AtomicBool,
    /// Luau's `interrupt`, from [`attach`](Self::attach) to [`detach`](Self::detach).
    interrupt: Mutex<Option<&'static AtomicPtr<()>>>,
    /// Wakes the script if it waits.
    wake: Notify,
}

pub(super) const STOPPED: &str = "the script that started this worker has ended";
/// Only a script that is about to end can see it. Its host gets the reason.
pub(super) const MUST_END: &str = "the script must end";

impl Stop {
    pub fn stop(&self) {
        let interrupt = self.lock();
        self.is_stopped.store(true, Ordering::Relaxed);
        if let Some(interrupt) = *interrupt {
            interrupt.store(RAISE_STOPPED, Ordering::Relaxed);
        }
        self.wake.notify_one();
    }

    /// Waits for that. Only one can.
    pub async fn stopped(&self) {
        while !self.is_stopped() {
            // It also returns for a call of `stop` since the look above.
            self.wake.notified().await;
        }
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Option<&'static AtomicPtr<()>>> {
        self.interrupt
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }

    /// Lets this stop the scripts of a VM.
    ///
    /// # Safety
    /// `l` must belong to an open [`Vm`](crate::Vm). Call [`detach`](Self::detach) before that closes.
    pub unsafe fn attach(&self, l: *mut lua_State) {
        // SAFETY: as above, so nothing uses it after the VM.
        let interrupt = unsafe { interrupt_of(l) };
        *self.lock() = Some(interrupt);
        if self.is_stopped() {
            interrupt.store(RAISE_STOPPED, Ordering::Relaxed);
        }
    }

    /// What it runs after this goes on, even if it was stopped.
    pub fn detach(&self) {
        if let Some(interrupt) = self.lock().take() {
            // Not one of a limit.
            let _ = interrupt.compare_exchange(
                RAISE_STOPPED,
                ptr::null_mut(),
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
    }
}

/// [`raise_stopped`], as Luau holds it. A limit of the VM leaves it there, unless its time is up. Then that ends the script.
const RAISE_STOPPED: *mut () = raise_stopped as *mut ();

/// Once this is set, Luau raises an error wherever the script is, and again if it catches that.
unsafe extern "C-unwind" fn raise_stopped(l: *mut lua_State, collecting: c_int) {
    // An error must not come in the middle of a collection.
    if collecting < 0 {
        // SAFETY: Luau calls this in a call of the script.
        unsafe {
            with_tasks(l, |tasks| tasks.was_interrupted = true);
            lua_rawcheckstack(l, 2);
            raise(l, MUST_END)
        }
    }
}
