//! What comes behind the head of a request or an answer, while it is outside of a VM.

use tokio::sync::{Semaphore, SemaphorePermit};

/// Its memory counts against a limit for the whole server until it is dropped.
pub struct Body {
    pub content: Vec<u8>,
    /// With one permit for each byte.
    room: &'static Semaphore,
    taken: Option<SemaphorePermit<'static>>,
}

impl Body {
    pub fn new(room: &'static Semaphore) -> Self {
        Self {
            content: Vec::new(),
            room,
            taken: None,
        }
    }

    /// `None` if there is no room for it now.
    pub fn add(&mut self, bytes: &[u8]) -> Option<()> {
        let count = u32::try_from(bytes.len()).ok()?;
        let more = self.room.try_acquire_many(count).ok()?;
        match &mut self.taken {
            Some(taken) => taken.merge(more),
            taken => *taken = Some(more),
        }
        self.content.extend_from_slice(bytes);
        Some(())
    }
}

impl AsRef<[u8]> for Body {
    fn as_ref(&self) -> &[u8] {
        &self.content
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bodies_share_the_room() {
        static ROOM: Semaphore = Semaphore::const_new(10);

        let mut first = Body::new(&ROOM);
        assert!(first.add(b"pears").is_some());
        assert!(first.add(b"figs").is_some());
        let mut second = Body::new(&ROOM);
        assert!(second.add(b"plums").is_none());
        drop(first);
        assert!(second.add(b"plums").is_some());
        assert_eq!(second.content, b"plums");
    }
}
