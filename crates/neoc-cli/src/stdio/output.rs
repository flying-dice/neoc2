//! Writes to stdout without holding up the script while nobody reads it: what there is no room for goes to a thread.

use std::{
    collections::VecDeque,
    io::{self, Write},
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

#[cfg(unix)]
use std::io::IsTerminal;
#[cfg(windows)]
use std::{fs::File, os::windows::io::AsHandle};

use luau_vm::flush_output;
#[cfg(unix)]
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    pipe::PIPE_BUF,
};
use tokio::sync::oneshot;

/// A text that [`write`] has begun with.
pub enum Writing {
    Done(io::Result<()>),
    /// The thread has the rest, and says when it is done with it.
    Waiting(oneshot::Receiver<io::Result<()>>),
}

impl Writing {
    pub async fn finish(self) -> io::Result<()> {
        match self {
            Self::Done(result) => result,
            Self::Waiting(done) => done
                .await
                .unwrap_or_else(|_| Err(io::Error::other("the thread that writes has stopped"))),
        }
    }
}

struct Rest {
    text: Vec<u8>,
    done: oneshot::Sender<io::Result<()>>,
}

struct Queue {
    /// In the order in which scripts have written them, whichever VM they are in.
    waiting: VecDeque<Rest>,
    /// Until nothing waits any more.
    has_thread: bool,
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    waiting: VecDeque::new(),
    has_thread: false,
});
static CHANGED: Condvar = Condvar::new();

/// Some outputs do not say how much they have room for, so the thread gets all of it, and usually is done at once. To wait for that keeps the order of this and of what is printed next.
const PATIENCE: Duration = Duration::from_millis(100);

/// Writes what `print` has left in C's buffer, and then this text. All of it comes behind what was begun here before. While the output is full, what is printed after this
/// can still come in between, as in Lute.
pub fn write(text: &[u8]) -> Writing {
    let mut queue = lock();
    let is_first = !queue.has_thread;
    let mut rest = text;
    let tells_room = tells_room();
    if is_first && tells_room {
        match write_what_fits(text) {
            Ok(Some(size)) if size == text.len() => return Writing::Done(Ok(())),
            Ok(size) => rest = &text[size.unwrap_or(0)..],
            Err(error) => return Writing::Done(Err(error)),
        }
    }
    // As in Lute, a copy, because it is written even if the script stops waiting for it.
    let mut copy = Vec::new();
    let room = copy.try_reserve_exact(rest.len());
    if let Err(error) = room.and_then(|()| queue.waiting.try_reserve(1)) {
        return Writing::Done(Err(error.into()));
    }
    copy.extend(rest);
    let (done, writing) = oneshot::channel();
    queue.waiting.push_back(Rest { text: copy, done });
    if is_first {
        /// Enough to write.
        const STACK_SIZE: usize = 128 << 10;

        queue.has_thread = true;
        let thread = thread::Builder::new().stack_size(STACK_SIZE);
        if thread.spawn(write_waiting).is_err() {
            drop(queue);
            write_waiting();
        } else if !tells_room {
            drop(CHANGED.wait_timeout_while(queue, PATIENCE, |queue| queue.has_thread));
        }
    }
    Writing::Waiting(writing)
}

/// Waits until all is written. Gives up and returns false once that takes too long.
pub fn finish_or_give_up() -> bool {
    const LONGEST: Duration = Duration::from_secs(2);

    let waited = CHANGED.wait_timeout_while(lock(), LONGEST, |queue| queue.has_thread);
    let (queue, _) = waited.unwrap_or_else(PoisonError::into_inner);
    !queue.has_thread
}

/// A panic leaves the queue complete, because nothing in here panics between two steps of a change.
fn lock() -> MutexGuard<'static, Queue> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Until nothing waits any more.
fn write_waiting() {
    loop {
        let mut queue = lock();
        let Some(rest) = queue.waiting.pop_front() else {
            queue.has_thread = false;
            CHANGED.notify_all();
            return;
        };
        drop(queue);
        // Nobody may wait for it any more.
        let _ = rest.done.send(write_all(&rest.text));
    }
}

/// Of a terminal, the system only says that it has room for something, and one write can wait there.
#[cfg(unix)]
fn tells_room() -> bool {
    !io::stdout().is_terminal()
}

/// Without waiting for a reader. Returns how much of it that was, or nothing if not even what was printed before could be written.
#[cfg(unix)]
fn write_what_fits(text: &[u8]) -> io::Result<Option<usize>> {
    let no_wait = Timespec::default();
    if !is_ready(Some(&no_wait))? {
        return Ok(None);
    }
    flush_output();
    // What Rust itself still has for stdout.
    io::stdout().flush()?;
    write_while_ready(text, Some(&no_wait)).map(Some)
}

/// Behind what was printed before.
#[cfg(unix)]
fn write_all(text: &[u8]) -> io::Result<()> {
    // C locks its buffer until all in it is written, so a script that prints meanwhile would wait for the reader too. And it loses what an output that never waits has no room for.
    is_ready(None)?;
    flush_output();
    write_while_ready(text, None).map(|_| ())
}

/// Whether there is room for `PIPE_BUF` before so much time is over, if there is a limit. C's buffer is as small for a pipe on Linux.
#[cfg(unix)]
fn is_ready(longest_wait: Option<&Timespec>) -> io::Result<bool> {
    let stdout = io::stdout();
    loop {
        match poll(&mut [PollFd::new(&stdout, PollFlags::OUT)], longest_wait) {
            Err(Errno::INTR) => {}
            result => return Ok(result? > 0),
        }
    }
}

/// Until there was no room for so long, or for as long as it takes. No more than `PIPE_BUF` at once, so that a pipe that is ready takes it without a wait.
#[cfg(unix)]
fn write_while_ready(text: &[u8], longest_wait: Option<&Timespec>) -> io::Result<usize> {
    let mut size = 0;
    while size < text.len() && is_ready(longest_wait)? {
        let end = text.len().min(size + PIPE_BUF);
        match rustix::io::write(io::stdout(), &text[size..end]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(written) => size += written,
            // Someone else has filled it meanwhile.
            Err(Errno::INTR | Errno::AGAIN) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(size)
}

/// Only a file, which has room for all.
#[cfg(windows)]
fn tells_room() -> bool {
    let file = io::stdout()
        .as_handle()
        .try_clone_to_owned()
        .map(File::from);
    file.and_then(|file| file.metadata())
        .is_ok_and(|about| about.is_file())
}

#[cfg(windows)]
fn write_what_fits(text: &[u8]) -> io::Result<Option<usize>> {
    write_all(text)?;
    Ok(Some(text.len()))
}

/// Behind what was printed before.
#[cfg(windows)]
fn write_all(text: &[u8]) -> io::Result<()> {
    flush_output();
    let mut stdout = io::stdout().lock();
    stdout.write_all(text)?;
    stdout.flush()
}
