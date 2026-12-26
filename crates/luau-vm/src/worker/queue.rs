//! The calls that a worker has not begun. A channel would keep those that were cancelled until the worker looks, which can be never.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use tokio::sync::Notify;

/// One worker takes from it, and any number of callers add to it.
pub(super) struct Queue<T> {
    waiting: Mutex<Waiting<T>>,
    /// Told of each change that the worker may wait for.
    changed: Notify,
}

pub(super) enum Taken<T> {
    Request(T),
    /// The one that was there has been cancelled.
    Nothing,
    /// Nobody can add one.
    End,
}

struct Waiting<T> {
    /// The first is the next.
    requests: BTreeMap<u64, T>,
    last_id: u64,
    /// Whether the callers or the worker have gone, so that nothing is added any more.
    is_closed: bool,
}

impl<T> Queue<T> {
    pub fn new() -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                requests: BTreeMap::new(),
                last_id: 0,
                is_closed: false,
            }),
            changed: Notify::new(),
        }
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Waiting<T>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Drops the request if the queue is closed.
    pub fn add(self: &Arc<Self>, request: T) -> Place<T> {
        let mut waiting = self.lock();
        waiting.last_id += 1;
        let id = waiting.last_id;
        if !waiting.is_closed {
            waiting.requests.insert(id, request);
        }
        drop(waiting);
        self.changed.notify_one();
        Place {
            queue: self.clone(),
            id,
        }
    }

    /// Waits until there is a request, or nobody can add one any more. A request stays in the queue until [`Self::take`], so that it can still be
    /// cancelled.
    pub async fn wait(&self) {
        loop {
            {
                let waiting = self.lock();
                if !waiting.requests.is_empty() || waiting.is_closed {
                    return;
                }
            }
            // It also returns for a change since the look above.
            self.changed.notified().await;
        }
    }

    /// The next request.
    pub fn take(&self) -> Taken<T> {
        let mut waiting = self.lock();
        match waiting.requests.pop_first() {
            Some((_, request)) => Taken::Request(request),
            None if waiting.is_closed => Taken::End,
            None => Taken::Nothing,
        }
    }

    /// For the callers: what is in it is still for the worker.
    pub fn close(&self) {
        self.lock().is_closed = true;
        self.changed.notify_one();
    }

    /// For the worker, when it ends.
    pub fn close_and_clear(&self) {
        let mut waiting = self.lock();
        waiting.is_closed = true;
        let requests = std::mem::take(&mut waiting.requests);
        drop(waiting);
        drop(requests);
    }
}

/// Takes the request out when it is dropped, unless the worker has it already.
#[must_use = "the request goes with it"]
pub(super) struct Place<T> {
    queue: Arc<Queue<T>>,
    id: u64,
}

impl<T> Drop for Place<T> {
    fn drop(&mut self) {
        let mut waiting = self.queue.lock();
        let request = waiting.requests.remove(&self.id);
        drop(waiting);
        // Not while the queue is locked.
        drop(request);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::run_end::block_on;

    fn count(queue: &Queue<&str>) -> usize {
        queue.lock().requests.len()
    }

    /// Otherwise a script could fill the memory with calls that it cancels while the worker is busy.
    #[test]
    fn what_is_cancelled_leaves_at_once() {
        let queue = Arc::new(Queue::new());
        let first = queue.add("first");
        for _ in 0..1000 {
            drop(queue.add("cancelled"));
        }
        let _last = queue.add("last");
        assert_eq!(count(&queue), 2);
        drop(first);
        assert_eq!(count(&queue), 1);
    }

    /// Its worker can be woken already, and not have come to it.
    #[test]
    fn what_is_cancelled_before_it_is_taken_never_runs() {
        let queue = Arc::new(Queue::new());
        let place = queue.add("cancelled");
        assert!(block_on(Some(Instant::now()), queue.wait()).is_some());
        drop(place);
        assert!(matches!(queue.take(), Taken::Nothing));
        queue.close();
        assert!(matches!(queue.take(), Taken::End));
    }

    #[test]
    fn what_comes_after_the_end_is_dropped() {
        let queue = Arc::new(Queue::new());
        let _some = queue.add("some");
        queue.close_and_clear();
        let _late = queue.add("for nobody");
        assert_eq!(count(&queue), 0);
    }
}
