//! Ends the script of a VM from another thread.

use std::{
    ptr,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicPtr, Ordering, fence},
    },
};

use tokio::sync::Notify;

/// Ends the script of one [`Vm`](crate::Vm), from any thread, whether it waits or is busy. [`Vm::stop_handle`](crate::Vm::stop_handle) gives it.
#[derive(Clone)]
pub struct StopHandle(Arc<Stop>);

impl StopHandle {
    /// Ends the script as a [limit](crate::Vm::limit) does: it cannot catch that, a Rust function or one of Luau's own that runs goes on to its end
    /// first, none starts after that, and
    /// [`run`](crate::Vm::run) returns an error. This does not wait for it. It is for good: each later script of the VM ends before it begins.
    pub fn stop(&self) {
        let interrupt = self.0.interrupt();
        self.0.is_stopped.store(true, Ordering::Relaxed);
        if let Some(Interrupt { field, value }) = &*interrupt {
            // SAFETY: the VM is open, because closing it needs the lock for `Stop::close`.
            unsafe { &**field }.store(*value, Ordering::Release);
        }
        drop(interrupt);
        self.0.has_stopped.notify_one();
    }
}

pub(crate) struct Stop {
    is_stopped: AtomicBool,
    /// Wakes a script that waits.
    has_stopped: Notify,
    /// None once the VM is closed.
    interrupt: Mutex<Option<Interrupt>>,
}

/// Luau's callback, and what to set there.
struct Interrupt {
    field: *const AtomicPtr<()>,
    value: *mut (),
}

// SAFETY: whoever makes a `Stop` promises that the field is there. The value is only stored.
unsafe impl Send for Interrupt {}

impl Stop {
    /// # Safety
    /// Until [`Self::close`], the field must be there, and any access to it atomic, because another thread sets it.
    pub unsafe fn new(field: &AtomicPtr<()>, value: *mut ()) -> Arc<Self> {
        Arc::new(Self {
            is_stopped: AtomicBool::new(false),
            has_stopped: Notify::new(),
            interrupt: Mutex::new(Some(Interrupt {
                field: ptr::from_ref(field),
                value,
            })),
        })
    }

    pub fn handle(self: &Arc<Self>) -> StopHandle {
        StopHandle(Arc::clone(self))
    }

    pub fn is_stopped(&self) -> bool {
        // Luau reads its callback without any order. Whoever is called by that must see this too.
        fence(Ordering::Acquire);
        self.is_stopped.load(Ordering::Relaxed)
    }

    /// Only the one thread of the VM may wait.
    pub async fn wait(&self) {
        while !self.is_stopped() {
            self.has_stopped.notified().await;
        }
    }

    /// After this, nothing sets the callback any more.
    pub fn close(&self) {
        *self.interrupt() = None;
    }

    fn interrupt(&self) -> MutexGuard<'_, Option<Interrupt>> {
        // Nothing can panic while it is locked.
        self.interrupt
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
