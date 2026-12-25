//! How much memory the copies between a script and its workers can have together. They are outside of Luau, so no limit of a VM counts them.

use std::{
    collections::HashMap,
    fmt,
    hash::Hash,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use crate::limits::size_text;

#[derive(Debug)]
pub(crate) struct Budget(Mutex<Account>);

/// Both change under one lock, so that whoever asks for room has the limit of now.
#[derive(Debug)]
struct Account {
    used_bytes: usize,
    limit_bytes: usize,
}

/// There is no room until others give theirs back. Nobody waits for that: who would have to give it back can be the one who asks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Full {
    limit_bytes: usize,
}

impl fmt::Display for Full {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "the values on their way between a script and its workers can have {} together: wait for some calls first",
            size_text(self.limit_bytes)
        )
    }
}

impl Budget {
    pub fn new(limit_bytes: usize) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Account {
            used_bytes: 0,
            limit_bytes,
        })))
    }

    /// Nothing panics halfway through a change.
    fn lock(&self) -> MutexGuard<'_, Account> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is in use stays, also if it is more than this.
    pub fn set_limit(&self, bytes: usize) {
        self.lock().limit_bytes = bytes;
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
        let mut account = self.budget.lock();
        let limit_bytes = account.limit_bytes;
        account.used_bytes = account
            .used_bytes
            .checked_add(bytes)
            .filter(|used| *used <= limit_bytes)
            .ok_or(Full { limit_bytes })?;
        drop(account);
        self.bytes += bytes;
        Ok(())
    }

    /// Call this after the memory is given back.
    fn shrink(&mut self, bytes: usize) {
        self.bytes -= bytes;
        self.budget.lock().used_bytes -= bytes;
    }

    /// For what moves to a larger place when `allocate` is called. Until it has moved, both count.
    fn move_to_larger(
        &mut self,
        old_bytes: usize,
        new_bytes: usize,
        allocate: impl FnOnce(),
    ) -> Result<(), Full> {
        self.grow(new_bytes)?;
        allocate();
        self.shrink(old_bytes);
        Ok(())
    }

    /// As `Vec::push`, but it makes room first.
    pub fn push<T>(&mut self, all: &mut Vec<T>, item: T) -> Result<(), Full> {
        if all.len() == all.capacity() {
            let old = all.capacity();
            let more = old.max(4);
            let bytes = |count: usize| count.saturating_mul(size_of::<T>());
            self.move_to_larger(bytes(old), bytes(old + more), || all.reserve_exact(more))?;
        }
        all.push(item);
        Ok(())
    }

    /// Makes room for one more entry in a map.
    pub fn reserve_one<K: Eq + Hash, V>(&mut self, map: &mut HashMap<K, V>) -> Result<(), Full> {
        if map.len() == map.capacity() {
            let old = map.capacity();
            let more = old.max(entries_in(16));
            let bytes = estimated_map_bytes::<K, V>;
            self.move_to_larger(bytes(old), bytes(old + more), || map.reserve(more))?;
        }
        Ok(())
    }
}

/// How many entries a `HashMap` has room for in so many places today, which Rust does not promise.
const fn entries_in(places: usize) -> usize {
    places / 8 * 7
}

/// What a `HashMap` allocates today, which Rust does not promise either: a power of two of places, each with a byte more, and 16 bytes at the end.
fn estimated_map_bytes<K, V>(entries: usize) -> usize {
    if entries == 0 {
        return 0;
    }
    let mut places = 16;
    while entries_in(places) < entries {
        places *= 2;
    }
    places * (size_of::<(K, V)>() + 1) + 16
}

impl Drop for Room {
    fn drop(&mut self) {
        self.shrink(self.bytes);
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
        // What is there stays when the limit falls below it.
        budget.set_limit(5);
        assert!(other.grow(0).is_err());
        drop(other);
        budget.room().grow(5).unwrap();
    }

    #[test]
    fn a_list_grows_only_with_room() {
        let budget = Budget::new(96);
        let (mut room, mut all) = (budget.room(), Vec::new());
        let fitted = (0_u64..).take_while(|i| room.push(&mut all, *i).is_ok());
        assert_eq!(fitted.count(), 8);
        assert_eq!(all.capacity(), 8);
        assert_eq!(room.bytes, 64);
    }

    #[test]
    fn a_map_grows_only_with_room() {
        // As much as 32 places of 17 bytes take, and 16 while it moves there.
        let budget = Budget::new(48 * 17 + 32);
        let (mut room, mut map) = (budget.room(), HashMap::<u64, u64>::new());
        let fitted = (0..).take_while(|i| {
            let has_room = room.reserve_one(&mut map).is_ok();
            has_room && map.insert(*i, *i).is_none()
        });
        assert_eq!(fitted.count(), 28);
        assert_eq!(map.capacity(), 28);
        assert_eq!(room.bytes, 32 * 17 + 16);
    }
}
