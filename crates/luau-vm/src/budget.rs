//! How much memory the copies between a script and its workers can have together. They are outside of Luau, so no limit of a VM counts them.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use crate::limits::size_text;

#[derive(Debug)]
pub(crate) struct Budget {
    used_bytes: AtomicUsize,
    most_bytes: usize,
}

/// There is no room until others give theirs back. Nobody waits for that: who would have to give it back can be the one who asks.
#[derive(Debug, PartialEq)]
pub(crate) struct Full {
    most_bytes: usize,
}

impl From<Full> for String {
    fn from(full: Full) -> Self {
        format!(
            "the values on their way between a script and its workers can have {} together: wait for some calls first",
            size_text(full.most_bytes)
        )
    }
}

impl Budget {
    pub fn new(most_bytes: usize) -> Arc<Self> {
        Arc::new(Self {
            used_bytes: AtomicUsize::new(0),
            most_bytes,
        })
    }

    pub fn room(self: &Arc<Self>) -> Room {
        Room {
            budget: self.clone(),
            bytes: 0,
        }
    }
}

/// A part of a budget, which gets it back when this is dropped. Keep it with what is in it.
#[derive(Debug)]
pub(crate) struct Room {
    budget: Arc<Budget>,
    bytes: usize,
}

impl Room {
    /// Call this before the memory is allocated.
    pub fn grow(&mut self, bytes: usize) -> Result<(), Full> {
        let Budget {
            used_bytes,
            most_bytes,
        } = &*self.budget;
        used_bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                used.checked_add(bytes).filter(|used| used <= most_bytes)
            })
            .map_err(|_| Full {
                most_bytes: *most_bytes,
            })?;
        self.bytes += bytes;
        Ok(())
    }

    /// As `Vec::push`, but it makes room first.
    pub fn push<T>(&mut self, all: &mut Vec<T>, item: T) -> Result<(), Full> {
        if all.len() == all.capacity() {
            let more = all.capacity().max(4);
            self.grow(more.saturating_mul(size_of::<T>()))?;
            all.reserve_exact(more);
        }
        all.push(item);
        Ok(())
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.budget
            .used_bytes
            .fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_gets_back_what_is_dropped() {
        let budget = Budget::new(10);
        let (mut one, mut other) = (budget.room(), budget.room());
        assert!(one.grow(11).is_err());
        one.grow(6).unwrap();
        one.grow(2).unwrap();
        assert!(other.grow(3).is_err());
        other.grow(2).unwrap();
        drop(one);
        other.grow(8).unwrap();
        assert!(other.grow(usize::MAX).is_err());
    }

    #[test]
    fn a_list_grows_only_with_room() {
        let budget = Budget::new(64);
        let (mut room, mut all) = (budget.room(), Vec::new());
        let fitted = (0_u64..).take_while(|i| room.push(&mut all, *i).is_ok());
        assert_eq!(fitted.count(), 8);
        assert_eq!(all.capacity(), 8);
    }
}
