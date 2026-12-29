//! What comes behind the head of a request or an answer, while it is outside of a VM.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// In bytes, for the bodies of an app's requests that no VM has taken yet.
pub const ROOM_FOR_BODIES: usize = 64 << 20;
/// In bytes, for the answers of an app that clients have not read yet.
pub const ROOM_FOR_ANSWERS: usize = 64 << 20;

/// What an app may hold outside of its VMs. Each app has its own, so none uses up that of another.
#[derive(Clone)]
pub struct Rooms {
    pub bodies: Arc<Semaphore>,
    pub answers: Arc<Semaphore>,
}

impl Default for Rooms {
    fn default() -> Self {
        Self {
            bodies: Arc::new(Semaphore::new(ROOM_FOR_BODIES)),
            answers: Arc::new(Semaphore::new(ROOM_FOR_ANSWERS)),
        }
    }
}

impl Rooms {
    /// `false` once only this has them: then they are empty, and new ones are as good.
    pub fn are_held(&self) -> bool {
        Arc::strong_count(&self.bodies) > 1 || Arc::strong_count(&self.answers) > 1
    }
}

/// Its memory takes up its room until it is dropped.
pub struct Body {
    pub content: Vec<u8>,
    /// With one permit for each byte.
    room: Arc<Semaphore>,
    taken: Option<OwnedSemaphorePermit>,
}

impl Body {
    pub fn new(room: Arc<Semaphore>) -> Self {
        Self {
            content: Vec::new(),
            room,
            taken: None,
        }
    }

    /// `None` if there is no room for it now.
    pub fn add(&mut self, bytes: &[u8]) -> Option<()> {
        let count = u32::try_from(bytes.len()).ok()?;
        let more = self.room.clone().try_acquire_many_owned(count).ok()?;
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
    fn the_bodies_of_a_room_share_it() {
        let room = Arc::new(Semaphore::new(10));
        let mut first = Body::new(room.clone());
        assert!(first.add(b"pears").is_some());
        assert!(first.add(b"figs").is_some());
        let mut second = Body::new(room);
        assert!(second.add(b"plums").is_none());
        drop(first);
        assert!(second.add(b"plums").is_some());
        assert_eq!(second.content, b"plums");
    }
}
