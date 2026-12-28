//! Bytes that come at one end and are used up at the other.

use std::{collections::TryReserveError, ops::Deref};

use super::add;

/// Dereferences to what is not used yet.
#[derive(Default)]
pub struct Buffer {
    bytes: Vec<u8>,
    /// So many of the first bytes are used. They go all at once, as moving the rest for each short frame would take long.
    used: usize,
}

impl Buffer {
    /// Adds what has come. How much that is, others say, so there may be no memory for it.
    pub fn add(&mut self, more: &[u8]) -> Result<(), TryReserveError> {
        self.remove_used();
        add(&mut self.bytes, more)
    }

    /// The first bytes are not needed any more.
    pub fn take(&mut self, count: usize) {
        self.used += count;
        if self.is_empty() {
            self.remove_used();
        }
    }

    pub fn clear(&mut self) {
        self.take(self.len());
    }

    /// A connection can stay for long after its largest message, so the memory for that does not.
    fn remove_used(&mut self) {
        const MOST_KEPT: usize = 64 << 10;

        if self.used == 0 {
            return;
        }
        self.bytes.drain(..self.used);
        self.used = 0;
        if self.bytes.len() <= MOST_KEPT {
            self.bytes.shrink_to(MOST_KEPT);
        }
    }
}

impl Deref for Buffer {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[self.used..]
    }
}
