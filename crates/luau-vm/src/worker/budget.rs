//! How much memory the copies between VMs can have. Luau does not count them as memory of a script.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Debug)]
pub(super) struct Budget {
    used_bytes: AtomicUsize,
    most_bytes: usize,
}

/// There is no room until others give theirs back.
#[derive(Debug, PartialEq)]
pub(super) struct Full;

impl Budget {
    pub fn new(most_bytes: usize) -> Arc<Self> {
        Arc::new(Self {
            used_bytes: AtomicUsize::new(0),
            most_bytes,
        })
    }

    /// What is larger than all of it can have it alone.
    pub fn reserve(self: &Arc<Self>, bytes: usize) -> Result<Room, Full> {
        self.used_bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                let together = used.saturating_add(bytes);
                (used == 0 || together <= self.most_bytes).then_some(together)
            })
            .map_err(|_| Full)?;
        Ok(Room {
            budget: self.clone(),
            bytes,
        })
    }
}

/// A part of a budget, which gets it back when this is dropped.
#[derive(Debug)]
#[must_use = "the room goes with it"]
pub(super) struct Room {
    budget: Arc<Budget>,
    bytes: usize,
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
        let large = budget.reserve(11).unwrap();
        assert_eq!(budget.reserve(1).err(), Some(Full));
        drop(large);
        let _some = budget.reserve(8).unwrap();
        assert_eq!(budget.reserve(3).err(), Some(Full));
        let _rest = budget.reserve(2).unwrap();
    }
}
