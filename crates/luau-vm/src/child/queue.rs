//! Calls on their way to another VM.

use std::{
    collections::{TryReserveError, VecDeque},
    mem,
    sync::{Mutex, MutexGuard, PoisonError},
    task::{Context, Waker},
};

pub(super) struct Queue<T>(Mutex<State<T>>);

struct State<T> {
    waiting: VecDeque<T>,
    is_closed: bool,
    /// What wakes the VM that takes them.
    waker: Option<Waker>,
}

impl<T> Queue<T> {
    pub fn new() -> Self {
        Self(Mutex::new(State {
            waiting: VecDeque::new(),
            is_closed: false,
            waker: None,
        }))
    }

    /// Drops it if the queue is closed. Fails if there is no memory for it: those whose callers were closed pile up while the other VM is busy.
    pub fn add(&self, item: T) -> Result<(), TryReserveError> {
        let mut state = self.lock();
        if state.is_closed {
            return Ok(());
        }
        state.waiting.try_reserve(1)?;
        state.waiting.push_back(item);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
        Ok(())
    }

    /// Whether one waits, or none can come any more. If not, the caller is woken once that changes.
    pub fn poll_waiting(&self, context: &Context) -> bool {
        let mut state = self.lock();
        state.waker = Some(context.waker().clone());
        state.is_closed || !state.waiting.is_empty()
    }

    pub fn take(&self) -> Option<T> {
        self.lock().waiting.pop_front()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_gives_what_came_first_and_keeps_nothing_once_closed() {
        let queue = Queue::new();
        let context = Context::from_waker(Waker::noop());
        assert!(!queue.poll_waiting(&context));
        queue.add("pears").unwrap();
        queue.add("plums").unwrap();
        assert!(queue.poll_waiting(&context));
        assert_eq!(queue.take(), Some("pears"));
        assert_eq!(queue.take(), Some("plums"));
        assert_eq!(queue.take(), None);

        queue.add("figs").unwrap();
        queue.close();
        queue.add("figs").unwrap();
        assert_eq!(queue.take(), None);
        assert!(queue.poll_waiting(&context));
    }
}
