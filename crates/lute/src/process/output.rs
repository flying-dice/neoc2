//! Reads what a program writes to stdout and to stderr, both at once, because the program waits if nobody reads one.

use std::io::{self, Read};

pub(super) use system::read_both;

const SIZE_OF_PART: usize = 64 << 10;

/// The size of what was read, which is 0 at the end.
fn read_part(source: &mut impl Read, part: &mut [u8]) -> io::Result<usize> {
    loop {
        match source.read(part) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            result => return result,
        }
    }
}

fn add(output: &mut Vec<u8>, part: &[u8], size: usize) -> io::Result<()> {
    if part.len() > size - output.len() {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    output.try_reserve(part.len())?;
    output.extend(part);
    Ok(())
}

#[cfg(unix)]
mod system {
    use std::{
        fs::File,
        io,
        os::fd::OwnedFd,
        process::{ChildStderr, ChildStdout},
    };

    use rustix::{
        event::{PollFd, PollFlags, poll},
        io::Errno,
    };

    use super::{SIZE_OF_PART, add, read_part};

    /// What comes from both until they are closed. An error as soon as one is longer than `size`, and then this has
    /// closed both, even if something that the program has started still writes.
    pub(crate) fn read_both(
        stdout: ChildStdout,
        stderr: ChildStderr,
        size: usize,
    ) -> io::Result<[Vec<u8>; 2]> {
        let sources: [OwnedFd; 2] = [stdout.into(), stderr.into()];
        let mut sources = sources.map(|source| Some(File::from(source)));
        let mut both = [Vec::new(), Vec::new()];
        let mut part = vec![0; SIZE_OF_PART];
        while let Some(place) = wait_for_one(&sources)? {
            let source = &mut sources[place];
            let read = source.as_mut().map(|source| read_part(source, &mut part));
            match read.transpose()? {
                None | Some(0) => *source = None,
                Some(read) => add(&mut both[place], &part[..read], size)?,
            }
        }
        Ok(both)
    }

    /// The place of one that has something to read or was closed. `None` if no source is left.
    fn wait_for_one(sources: &[Option<File>; 2]) -> io::Result<Option<usize>> {
        let left = sources.iter().enumerate();
        let left: Vec<_> = left
            .filter_map(|(place, source)| Some((place, source.as_ref()?)))
            .collect();
        if left.is_empty() {
            return Ok(None);
        }
        let mut asked: Vec<_> = left
            .iter()
            .map(|&(_, source)| PollFd::new(source, PollFlags::IN))
            .collect();
        loop {
            match poll(&mut asked, None) {
                Err(Errno::INTR) => continue,
                result => result?,
            };
            let ready = asked.iter().position(|one| !one.revents().is_empty());
            if let Some(ready) = ready {
                return Ok(Some(left[ready].0));
            }
        }
    }
}

#[cfg(not(unix))]
mod system {
    use std::{
        io::{self, Read},
        process::{ChildStderr, ChildStdout},
        sync::mpsc::{self, SyncSender},
        thread,
    };

    use super::{SIZE_OF_PART, add, read_part};

    /// What comes from both until they are closed. An error as soon as one is longer than `size`.
    pub(crate) fn read_both(
        stdout: ChildStdout,
        stderr: ChildStderr,
        size: usize,
    ) -> io::Result<[Vec<u8>; 2]> {
        // The threads wait if this one cannot keep up.
        let (sender, receiver) = mpsc::sync_channel(1);
        let read = |place, source: Box<dyn Read + Send>| {
            let sender = sender.clone();
            thread::Builder::new().spawn(move || send_parts(source, &sender, place))
        };
        read(0, Box::new(stdout))?;
        read(1, Box::new(stderr))?;
        drop(sender);
        let mut both = [Vec::new(), Vec::new()];
        for (place, part) in receiver {
            add(&mut both[place], &part?, size)?;
        }
        Ok(both)
    }

    /// Sends what comes from there until its end, or until nobody receives it any more. After an error nobody does.
    /// What the program has started can then still keep the pipe open, and the thread with it, but no more than a part
    /// of the output. Windows can only end such a wait through functions that Rust calls unsafe.
    fn send_parts(
        mut source: impl Read,
        sender: &SyncSender<(usize, io::Result<Vec<u8>>)>,
        place: usize,
    ) {
        let mut part = vec![0; SIZE_OF_PART];
        loop {
            let read = match read_part(&mut source, &mut part) {
                Ok(0) => return,
                read => read.map(|size| part[..size].to_vec()),
            };
            let has_failed = read.is_err();
            if sender.send((place, read)).is_err() || has_failed {
                return;
            }
        }
    }
}
