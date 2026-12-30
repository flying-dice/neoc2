//! Copies of what a script passes to a native module.

use neoc_module::{
    KeptData,
    interface::{Data, NamedData, Text},
};

use crate::state::try_copy;

/// Copies, which take no more memory than there is room for. This is counted before anything is copied, but without what the allocator adds.
pub struct Copies {
    kept: KeptData,
    bytes: usize,
    /// Of `room` too.
    temporary_bytes: usize,
    room: usize,
}

pub enum NoRoom {
    /// The copies would take more than that.
    Limit,
    /// The system has no memory for a text.
    Memory,
}

#[cfg(test)]
thread_local! {
    /// As if the system had no memory for a text.
    pub static NO_MEMORY_FOR_TEXTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl Copies {
    pub fn new(room: usize) -> Self {
        Self {
            kept: KeptData::default(),
            bytes: 0,
            temporary_bytes: 0,
            room,
        }
    }

    /// The copies, and how many bytes they take.
    pub fn finish(mut self) -> (KeptData, usize) {
        self.kept.shrink_to_fit();
        (self.kept, self.bytes)
    }

    /// For what stays as long as the copies.
    pub fn add(&mut self, bytes: usize) -> Result<(), NoRoom> {
        self.bytes = self.bytes.saturating_add(bytes);
        self.check()
    }

    /// For what is only there until [`Self::remove_temporary`].
    pub fn add_temporary(&mut self, bytes: usize) -> Result<(), NoRoom> {
        self.temporary_bytes = self.temporary_bytes.saturating_add(bytes);
        self.check()
    }

    pub fn remove_temporary(&mut self, bytes: usize) {
        self.temporary_bytes -= bytes;
    }

    fn check(&self) -> Result<(), NoRoom> {
        let all = self.bytes.saturating_add(self.temporary_bytes);
        if all > self.room {
            Err(NoRoom::Limit)
        } else {
            Ok(())
        }
    }

    pub fn text(&mut self, text: &[u8]) -> Result<Text, NoRoom> {
        self.add_place::<Box<[u8]>>()?;
        self.add(text.len())?;
        #[cfg(test)]
        if NO_MEMORY_FOR_TEXTS.get() {
            return Err(NoRoom::Memory);
        }
        let copy = try_copy(text).ok_or(NoRoom::Memory)?;
        Ok(self.kept.own_text(copy.into_boxed_slice()))
    }

    /// Each of the items must have its [place](Self::add_place) already.
    pub fn list(&mut self, items: Vec<Data>) -> Result<Data, NoRoom> {
        self.remove_temporary(items.len() * size_of::<Data>());
        self.add_place::<Vec<Data>>()?;
        Ok(self.kept.list(items))
    }

    /// As [`Self::list`].
    pub fn map(&mut self, named: Vec<NamedData>) -> Result<Data, NoRoom> {
        self.remove_temporary(named.len() * size_of::<NamedData>());
        self.add_place::<Vec<NamedData>>()?;
        Ok(self.kept.map(named))
    }

    /// For [`Payload::data`](neoc_module::interface::Payload).
    pub fn pointer_to(&mut self, data: Data) -> Result<*const Data, NoRoom> {
        self.add_place::<Vec<Data>>()?;
        self.add(size_of::<Data>())?;
        Ok(self.kept.pointer_to(data))
    }

    /// For one more in a `Vec`, which can have twice as many places until it no longer grows.
    pub fn add_place<T>(&mut self) -> Result<(), NoRoom> {
        self.add(size_of::<T>())?;
        self.add_temporary(size_of::<T>())
    }
}
