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
    /// How many bytes all in it can have. One that is larger than that has the queue for itself.
    most_bytes: usize,
}

struct Waiting<Request> {
    /// The first is the next. Each comes with how many bytes it has.
    requests: BTreeMap<u64, (Request, usize)>,
    /// How many bytes they have together.
    bytes: usize,
    last_id: u64,
    /// Whether the callers or the worker have gone, so that nothing is added any more.
    is_closed: bool,
}

impl<Request> Waiting<Request> {
    fn count_out(&mut self, (request, bytes): (Request, usize)) -> Request {
        self.bytes -= bytes;
        request
    }
}

/// The queue has no room for a request until the worker has taken others.
#[derive(Debug, PartialEq)]
pub(super) struct Full;

impl<Request> Queue<Request> {
    pub fn new(most_bytes: usize) -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                requests: BTreeMap::new(),
                bytes: 0,
                last_id: 0,
                is_closed: false,
            }),
            changed: Notify::new(),
            most_bytes,
        }
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Waiting<Request>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Drops the request if the queue is closed.
    pub fn add(self: &Arc<Self>, request: Request, bytes: usize) -> Result<Place<Request>, Full> {
        let mut waiting = self.lock();
        let together = waiting.bytes.saturating_add(bytes);
        if together > self.most_bytes && !waiting.requests.is_empty() {
            return Err(Full);
        }
        waiting.last_id += 1;
        let id = waiting.last_id;
        if !waiting.is_closed {
            waiting.requests.insert(id, (request, bytes));
            waiting.bytes = together;
        }
        drop(waiting);
        self.changed.notify_one();
        Ok(Place {
            queue: self.clone(),
            id,
        })
    }

    /// The next request, or nothing when none is left and nobody can add one.
    pub async fn next(&self) -> Option<Request> {
        loop {
            {
                let mut waiting = self.lock();
                if let Some((_, request)) = waiting.requests.pop_first() {
                    return Some(waiting.count_out(request));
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
        waiting.bytes = 0;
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
        let request = request.map(|request| waiting.count_out(request));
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
        let queue = Arc::new(Queue::new(10));
        let first = queue.add("first", 5).unwrap();
        for _ in 0..1000 {
            drop(queue.add("cancelled", 5).unwrap());
        }
        let _last = queue.add("last", 5).unwrap();
        assert_eq!(count(&queue), 2);
        drop(first);
        assert_eq!(count(&queue), 1);
    }

    #[test]
    fn what_waits_has_so_much_room() {
        let queue = Arc::new(Queue::new(10));
        let first = queue.add("larger than all of it", 11).unwrap();
        assert_eq!(queue.add("no room", 1).err(), Some(Full));
        drop(first);
        let _some = queue.add("some", 8).unwrap();
        assert_eq!(queue.add("too much", 3).err(), Some(Full));
        let _rest = queue.add("the rest", 2).unwrap();
        queue.close_and_clear();
        let _late = queue.add("for nobody", 1).unwrap();
        assert_eq!(count(&queue), 0);
    }
}
