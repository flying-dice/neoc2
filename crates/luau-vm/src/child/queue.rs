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

/// Takes a call out of the queue when this is dropped, if it is still there.
pub(super) struct Withdrawal<T> {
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
    pub fn add(self: &Arc<Self>, item: T) -> Option<Withdrawal<T>> {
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
        Some(Withdrawal { queue, number })
    }

    /// Whether one waits, or none can come any more. If not, the caller is woken once that changes.
    pub fn poll_waiting(&self, context: &Context) -> bool {
        let mut state = self.lock();
        state.waker = Some(context.waker().clone());
        state.is_closed || !state.waiting.is_empty()
    }

    pub fn take(&self) -> Option<T> {
        let first = self.lock().waiting.pop_first();
        first.map(|(_, item)| item)
    }

    pub fn is_closed(&self) -> bool {
        self.lock().is_closed
    }

    /// Drops all that wait, and all that come later.
    pub fn close(&self) {
        let mut state = self.lock();
        state.is_closed = true;
        let waiting = mem::take(&mut state.waiting);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
        drop(state);
        // Without the lock, because this can wake callers.
        drop(waiting);
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Drop for Withdrawal<T> {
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
        assert!(!queue.poll_waiting(&context));
        let pears = queue.add("pears");
        let plums = queue.add("plums");
        let figs = queue.add("figs");
        drop(pears);
        assert_eq!(queue.lock().waiting.len(), 2);
        assert!(queue.poll_waiting(&context));
        assert_eq!(queue.take(), Some("plums"));
        drop(plums);
        assert_eq!(queue.take(), Some("figs"));
        assert_eq!(queue.take(), None);
        drop(figs);

        let _kept = queue.add("pears");
        queue.close();
        assert_eq!(queue.lock().waiting.len(), 0);
        assert!(queue.add("plums").is_none());
    }
}
