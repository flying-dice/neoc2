//! Calls on their way to another VM, which the caller can take back.

use std::{
    collections::BTreeMap,
    mem,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Waker},
};

pub(super) struct Queue<T>(Mutex<State<T>>);

struct State<T> {
    /// By number, so that the first has come first.
    waiting: BTreeMap<u64, T>,
    next: u64,
    is_closed: bool,
    /// What wakes the VM that takes them.
    waker: Option<Waker>,
}

/// One that the queue has, unless it was taken. Dropping this takes it out.
pub(super) struct Place<T> {
    queue: Arc<Queue<T>>,
    number: u64,
}

impl<T> Queue<T> {
    pub fn new() -> Self {
        Self(Mutex::new(State {
            waiting: BTreeMap::new(),
            next: 0,
            is_closed: false,
            waker: None,
        }))
    }

    /// Drops it if the queue is closed.
    pub fn add(self: &Arc<Self>, item: T) -> Option<Place<T>> {
        let mut state = self.lock();
        if state.is_closed {
            return None;
        }
        let number = state.next;
        state.next += 1;
        state.waiting.insert(number, item);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
        drop(state);
        let queue = self.clone();
        Some(Place { queue, number })
    }

    /// If there is none, the next one wakes the caller.
    pub fn take(&self, context: &Context) -> Option<T> {
        let mut state = self.lock();
        let first = state.waiting.pop_first();
        if first.is_none() {
            state.waker = Some(context.waker().clone());
        }
        first.map(|(_, item)| item)
    }

    /// Drops all that wait, and all that come later.
    pub fn close(&self) {
        let mut state = self.lock();
        state.is_closed = true;
        let waiting = mem::take(&mut state.waiting);
        drop(state);
        // Without the lock, because this can wake callers.
        drop(waiting);
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Drop for Place<T> {
    fn drop(&mut self) {
        let item = self.queue.lock().waiting.remove(&self.number);
        // Without the lock, because it can be large.
        drop(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_nothing_that_was_taken_back() {
        let queue = Arc::new(Queue::new());
        let context = Context::from_waker(Waker::noop());
        let pears = queue.add("pears");
        let plums = queue.add("plums");
        let figs = queue.add("figs");
        drop(pears);
        assert_eq!(queue.lock().waiting.len(), 2);
        assert_eq!(queue.take(&context), Some("plums"));
        drop(plums);
        assert_eq!(queue.take(&context), Some("figs"));
        assert_eq!(queue.take(&context), None);
        drop(figs);

        let _kept = queue.add("pears");
        queue.close();
        assert_eq!(queue.lock().waiting.len(), 0);
        assert!(queue.add("plums").is_none());
    }
}
