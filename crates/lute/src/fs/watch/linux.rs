use std::{
    io,
    mem::MaybeUninit,
    os::fd::{AsFd, OwnedFd},
    path::Path,
    thread,
};

use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags},
    io::Errno,
    pipe::{PipeFlags, pipe_with},
};

use super::{Change, Tell};

/// The end of a pipe that nothing is written to. Once it is dropped, the thread that waits for changes ends.
pub struct Source(#[expect(dead_code, reason = "it is there to be dropped")] OwnedFd);

impl Source {
    pub fn of(path: &Path, tell: Tell) -> io::Result<Self> {
        // The same as in libuv.
        let changes = WatchFlags::ATTRIB
            | WatchFlags::CREATE
            | WatchFlags::MODIFY
            | WatchFlags::DELETE
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO;
        let events = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        inotify::add_watch(&events, path, changes)?;
        let path = path.as_os_str().as_encoded_bytes();
        let own_name = path.rsplit(|&byte| byte == b'/').next();
        let own_name = own_name.unwrap_or_default().to_owned();
        let (is_dropped, source) = pipe_with(PipeFlags::CLOEXEC)?;
        // Not one of tokio's, which the end of the program would wait for.
        thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || tell_all(&events, &is_dropped, &own_name, &tell))?;
        Ok(Self(source))
    }
}

fn tell_all(events: &OwnedFd, is_dropped: &OwnedFd, own_name: &[u8], tell: &Tell) {
    loop {
        let found = match wait(events, is_dropped) {
            Ok(true) => read_all(events, own_name),
            Ok(false) => return,
            Err(error) => Err(error),
        };
        let has_failed = found.is_err();
        if tell.send(found).is_err() || has_failed {
            return;
        }
    }
}

/// Whether something has changed. If not, nobody wants to know any more.
fn wait(events: &OwnedFd, is_dropped: &OwnedFd) -> io::Result<bool> {
    let of = |file| PollFd::from_borrowed_fd(file, PollFlags::IN);
    let mut files = [of(events.as_fd()), of(is_dropped.as_fd())];
    while let Err(error) = poll(&mut files, None) {
        if error != Errno::INTR {
            return Err(error.into());
        }
    }
    Ok(files[1].revents().is_empty())
}

/// All that there are by now.
fn read_all(events: &OwnedFd, own_name: &[u8]) -> io::Result<Vec<Change>> {
    let mut buffer = [MaybeUninit::uninit(); 4096];
    let mut reader = inotify::Reader::new(events, &mut buffer);
    let mut changes = Vec::new();
    loop {
        let event = match reader.next() {
            Ok(event) => event,
            Err(Errno::AGAIN) => return Ok(changes),
            Err(Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        };
        let happened = event.events();
        // Too much has happened at once, and nobody knows what is missing. libuv says nothing of it.
        if happened.contains(ReadFlags::QUEUE_OVERFLOW) {
            continue;
        }
        let content = ReadFlags::ATTRIB | ReadFlags::MODIFY;
        let name = event.file_name().map_or(own_name, |name| name.to_bytes());
        changes.push(Change {
            name: name.to_owned(),
            is_content: happened.intersects(content),
            // Anything else, as in libuv. So a folder in it that gets other permissions counts as renamed too, because the system also says that
            // it is a folder.
            is_name: !(happened - content).is_empty(),
        });
    }
}
