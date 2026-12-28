//! The requests of an app that wait for a VM. A VM takes one when its thread looks here, so one that calculates never holds one back.
//!
//! A channel would wake one receiver for each request, and that can be a VM that has asked for a request and calculates by now.

use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
};

use tokio::{sync::Notify, task::yield_now};

pub struct Queue<T> {
    waiting: Mutex<Waiting<T>>,
    /// Wakes all who wait in [`Self::take`].
    changed: Notify,
    most: usize,
}

struct Waiting<T> {
    items: VecDeque<(u64, T)>,
    last_number: u64,
    is_closed: bool,
}

/// Takes the item out of the queue when this is dropped, if nobody has it yet.
pub struct Place<'queue, T> {
    queue: &'queue Queue<T>,
    number: u64,
}

pub enum Refused {
    Full,
    Closed,
}

impl<T> Queue<T> {
    pub fn new(most: usize) -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                items: VecDeque::new(),
                last_number: 0,
                is_closed: false,
            }),
            changed: Notify::new(),
            most,
        }
    }

    pub fn add(&self, item: T) -> Result<Place<'_, T>, Refused> {
        let mut waiting = self.waiting();
        if waiting.is_closed {
            return Err(Refused::Closed);
        }
        if waiting.items.len() >= self.most {
            return Err(Refused::Full);
        }
        waiting.last_number += 1;
        let number = waiting.last_number;
        waiting.items.push_back((number, item));
        drop(waiting);
        self.changed.notify_waiters();
        Ok(Place {
            queue: self,
            number,
        })
    }

    /// The one that has waited longest, once there is one. `None` after [`Self::close`].
    ///
    /// Before it looks, it lets the other tasks of its thread go on. If one of them calculates, the item is still here for other threads.
    pub async fn take(&self) -> Option<T> {
        loop {
            // From here on it hears of changes, also of one before it waits.
            let changed = self.changed.notified();
            yield_now().await;
            {
                let mut waiting = self.waiting();
                if waiting.is_closed {
                    return None;
                }
                if let Some((_, item)) = waiting.items.pop_front() {
                    return Some(item);
                }
            }
            changed.await;
        }
    }

    /// Drops all that wait.
    pub fn close(&self) {
        let items = {
            let mut waiting = self.waiting();
            waiting.is_closed = true;
            std::mem::take(&mut waiting.items)
        };
        drop(items);
        self.changed.notify_waiters();
    }

    pub fn is_closed(&self) -> bool {
        self.waiting().is_closed
    }

    fn waiting(&self) -> MutexGuard<'_, Waiting<T>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<T> Drop for Place<'_, T> {
    fn drop(&mut self) {
        let mut waiting = self.queue.waiting();
        // The numbers are in order.
        let place = waiting
            .items
            .binary_search_by_key(&self.number, |(number, _)| *number);
        let item = place.ok().and_then(|place| waiting.items.remove(place));
        drop(waiting);
        drop(item);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        future::Future,
        pin::{Pin, pin},
        task::{Context, Poll, Waker},
    };

    use super::*;

    /// The first time, it only lets others go on.
    fn poll<F: Future>(mut future: Pin<&mut F>) -> Poll<F::Output> {
        let mut context = Context::from_waker(Waker::noop());
        let _ = future.as_mut().poll(&mut context);
        future.poll(&mut context)
    }

    #[test]
    fn whoever_looks_first_takes_the_item() {
        let queue = Queue::new(2);
        let (mut busy, mut free) = (pin!(queue.take()), pin!(queue.take()));
        assert!(poll(busy.as_mut()).is_pending());
        assert!(poll(free.as_mut()).is_pending());
        let _place = queue.add("pears").ok();
        assert_eq!(poll(free), Poll::Ready(Some("pears")));
        assert!(poll(busy).is_pending());
    }

    #[test]
    fn nothing_waits_for_somebody_who_has_gone() {
        let queue = Queue::new(2);
        let first = queue.add("pears");
        let _second = queue.add("plums").ok();
        assert!(matches!(queue.add("figs"), Err(Refused::Full)));
        drop(first);
        assert_eq!(poll(pin!(queue.take())), Poll::Ready(Some("plums")));
    }

    #[test]
    fn the_end_wakes_all() {
        let queue = Queue::<()>::new(1);
        let mut waiting = pin!(queue.take());
        assert!(poll(waiting.as_mut()).is_pending());
        queue.close();
        assert_eq!(poll(waiting), Poll::Ready(None));
        assert!(matches!(queue.add(()), Err(Refused::Closed)));
    }
}
