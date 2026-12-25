//! The calls that a worker has not begun. A channel would keep those that were cancelled until the worker looks, which can be never.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use tokio::sync::Notify;

/// One worker takes from it, and any number of callers add to it.
pub(super) struct Queue<Request> {
    waiting: Mutex<Waiting<Request>>,
    /// Told of each change that the worker may wait for.
    changed: Notify,
}

struct Waiting<Request> {
    /// The first is the next.
    requests: BTreeMap<u64, Request>,
    last_id: u64,
    /// Whether the callers or the worker have gone, so that nothing is added any more.
    is_closed: bool,
}

impl<Request> Queue<Request> {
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
    fn lock(&self) -> MutexGuard<'_, Waiting<Request>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Drops the request if the queue is closed.
    pub fn add(self: &Arc<Self>, request: Request) -> Place<Request> {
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

    /// The next request, or nothing when none is left and nobody can add one.
    pub async fn next(&self) -> Option<Request> {
        loop {
            {
                let mut waiting = self.lock();
                if let Some((_, request)) = waiting.requests.pop_first() {
                    return Some(request);
                }
                if waiting.is_closed {
                    return None;
                }
            }
            // It also returns for a change since the look above.
            self.changed.notified().await;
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
pub(super) struct Place<Request> {
    queue: Arc<Queue<Request>>,
    id: u64,
}

impl<Request> Drop for Place<Request> {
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
    use super::*;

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

    #[test]
    fn what_comes_after_the_end_is_dropped() {
        let queue = Arc::new(Queue::new());
        let _some = queue.add("some");
        queue.close_and_clear();
        let _late = queue.add("for nobody");
        assert_eq!(count(&queue), 0);
    }
}
