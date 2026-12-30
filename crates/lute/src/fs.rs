//! Files and folders. A path is bytes, as in scripts: on Unix any, elsewhere UTF-8.
//!
//! As in Lute, each function asks the system on another thread, so that the other tasks of a script go on until it has answered, and needs tokio
//! around it. An error says why it failed, and not for which path, which only the caller has exactly as the script wrote it.

mod handles;
#[cfg_attr(unix, path = "fs/unix.rs")]
#[cfg_attr(windows, path = "fs/windows.rs")]
mod platform;
mod watch;

use std::{
    fs,
    future::{pending, poll_fn},
    io::{self, Read, Write},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use tokio::{sync::oneshot, task::spawn_blocking};

pub use self::watch::{WatchGroup, Watcher, has_changes, new_watch_group, take_changes};
use crate::{
    MAX_TEXT_SIZE,
    error::Error,
    net,
    order::{Kind, let_others_first},
    os_text, system_error,
    thread_bound::OnItsThread,
};

/// Opens a file and gives its handle, for the functions below. `mode` has any of these letters, in any order, and as often as anybody likes. This is not
/// quite what C does with them:
///
/// - `r` changes nothing: a file is open to read if nothing else is said.
/// - `w` opens it to write, and empties it or makes it.
/// - `a` opens it to write to its end. The file must be there.
/// - `x` makes the file, which must not be there yet. Without `w`, `a` or `+`, it is only open to read.
/// - `+` opens it to read and to write. A `w` or `a` behind it is an error on Windows, and leaves a file that can do neither elsewhere.
///
/// Hidden so that the bindgen does not offer it to scripts: `neoc` gives them the handle.
#[doc(hidden)]
pub async fn open(path: &[u8], mode: &str) -> Result<Opened, Error> {
    let _on_its_thread = OnItsThread::new();
    let mode = Mode::of(mode).ok_or_else(|| Error::UnknownMode(mode.to_owned()))?;
    let path = path_of(path)?;
    let handle = handles::next_number()?;
    let file = on_a_thread(move || platform::open(&path, mode)).await;
    let file = file.map_err(Error::File)?;
    handles::keep(handle, file);
    Ok(Opened { handle })
}

/// Closes the file when this is dropped, unless a script has taken the handle with [`take`]. Otherwise, the file that a closed coroutine has
/// waited for would stay open, and whoever reads from a pipe that is open here would wait for ever.
#[doc(hidden)]
pub struct Opened {
    pub handle: usize,
}

impl Drop for Opened {
    fn drop(&mut self) {
        handles::close_if_untaken(self.handle);
    }
}

/// From now on, the file is open until the script closes it.
pub fn take(handle: usize) {
    handles::take(handle);
}

/// What the letters of a mode come to.
#[derive(Clone, Copy, Default)]
struct Mode {
    writes: bool,
    reads_and_writes: bool,
    appends: bool,
    creates: bool,
    empties: bool,
    is_new: bool,
    /// Who may do what with a file that this makes, on Unix.
    permissions: u32,
}

impl Mode {
    /// `None` if there is another letter.
    fn of(letters: &str) -> Option<Self> {
        let mut mode = Self::default();
        for letter in letters.chars() {
            match letter {
                'r' => {}
                'w' => {
                    (mode.writes, mode.empties, mode.creates) = (true, true, true);
                    mode.permissions = 0o666;
                }
                'x' => {
                    (mode.creates, mode.is_new) = (true, true);
                    mode.permissions = 0o700;
                }
                'a' => (mode.writes, mode.appends) = (true, true),
                '+' => {
                    (mode.writes, mode.reads_and_writes) = (false, true);
                    if mode.empties {
                        mode.permissions = 0o777;
                    }
                }
                _ => return None,
            }
        }
        Some(mode)
    }
}

/// What is in the file from where the last call has stopped to its end. An error if that is more than a script can have
/// in a text, as it is for a device that never ends.
pub async fn read(handle: usize) -> Result<Vec<u8>, Error> {
    let _on_its_thread = OnItsThread::new();
    let file = handles::get(handle)?;
    let start = on_a_thread({
        let file = file.clone();
        move || read_up_to(&file, FIRST_PART)
    });
    let start = start.await.map_err(Error::Reading)?;
    if start.is_empty() {
        return Ok(start);
    }
    let contents = on_a_thread(move || read_rest_within(&file, start, MAX_TEXT_SIZE)).await;
    contents.map_err(Error::Reading)
}

/// Lute reads and writes in parts of this size, and other coroutines have their turn after each. It would be slow to do the same, but one turn shows in a script, so the first part is alone.
const FIRST_PART: usize = 4096;

fn read_up_to(mut file: &fs::File, size: usize) -> io::Result<Vec<u8>> {
    let mut part = vec![0; size];
    let size = loop {
        match file.read(&mut part) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            read => break read?,
        }
    };
    part.truncate(size);
    Ok(part)
}

/// Behind what was read already.
fn read_rest_within(file: &fs::File, mut contents: Vec<u8>, size: usize) -> io::Result<Vec<u8>> {
    let left = size.saturating_sub(contents.len());
    let mut up_to_one_too_many = file.take(left as u64 + 1);
    if up_to_one_too_many.read_to_end(&mut contents)? > left {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(contents)
}

/// Writes all of it where the last call has stopped, or at the end of a file that was opened with an `a`.
pub async fn write(handle: usize, contents: &[u8]) -> Result<(), Error> {
    let _on_its_thread = OnItsThread::new();
    let file = handles::get(handle)?;
    let (start, rest) = contents.split_at(contents.len().min(FIRST_PART));
    write_part(&file, start).await?;
    // Copied only now, so that many calls of a script that is busy do not each keep a copy of all.
    if !rest.is_empty() {
        write_part(&file, rest).await?;
    }
    Ok(())
}

async fn write_part(file: &Arc<fs::File>, contents: &[u8]) -> Result<(), Error> {
    let file = file.clone();
    let mut copy = Vec::new();
    let room = copy.try_reserve_exact(contents.len());
    room.map_err(|_| Error::NotEnoughMemory)?;
    copy.extend_from_slice(contents);
    let written = on_a_thread(move || {
        let mut file = &*file;
        // Without contents, `write_all` does not call the system, and so would accept a file that is only open to read.
        if copy.is_empty() {
            return file.write(&copy).map(drop);
        }
        file.write_all(&copy)
    });
    written.await.map_err(Error::Writing)
}

/// Closes what the scripts of this thread have left open. For `neoc`, and hidden so that the bindgen does not offer it to scripts.
#[doc(hidden)]
pub fn close_all() {
    handles::close_all();
}

/// Whether nobody has closed the file.
pub fn is_open(handle: usize) -> bool {
    handles::get(handle).is_ok()
}

/// Nothing can use the handle afterwards.
pub async fn close(handle: usize) -> Result<(), Error> {
    let _on_its_thread = OnItsThread::new();
    let file = handles::remove(handle)?;
    let closed = on_a_thread(move || {
        drop(file);
        Ok(())
    });
    closed.await.map_err(Error::File)
}

/// Removes a file or a link, but no folder.
pub async fn remove(path: &[u8]) -> Result<(), Error> {
    with_path(path, platform::remove).await
}

/// Whether there is something. On Unix, a link counts as what it leads to. It is an error if the system cannot say, such
/// as inside of a folder that nobody may enter.
pub async fn exists(path: &[u8]) -> Result<bool, Error> {
    with_path(path, |path| match platform::find(path) {
        Ok(()) => Ok(true),
        // Windows has several codes for it.
        Err(error) if system_error::words(&error) == system_error::NOT_FOUND => Ok(false),
        Err(error) => Err(error),
    })
    .await
}

/// `file`, `dir`, `fifo`, `socket`, `char`, `block` or `unknown`, for what a link leads to.
pub async fn file_type(path: &[u8]) -> Result<String, Error> {
    with_path(platform::path_to_look_up(path), |path| {
        if platform::is_null_device(path) {
            return Ok("char".to_owned());
        }
        let found = fs::metadata(path)?;
        Ok(platform::type_label(found.file_type()).to_owned())
    })
    .await
}

/// What the system knows of the file or folder that a path leads to: its type as [`file_type`] says it, its size in bytes, whether the file system
/// has noted that nobody may write to it, and when it was created, last read and last changed. Each of these three times is two texts
/// with numbers: the seconds since 1970, below 0 for one before that, and the nanoseconds after that second.
pub async fn metadata(path: &[u8]) -> Result<((String, f64), (bool, Vec<String>)), Error> {
    with_path(platform::path_to_look_up(path), |path| {
        if platform::is_null_device(path) {
            let never = vec!["0".to_owned(); 6];
            return Ok((("char".to_owned(), 0.0), (false, never)));
        }
        let found = fs::metadata(path)?;
        let times = [
            platform::creation_time(&found),
            found.accessed()?,
            found.modified()?,
        ];
        let times = times.into_iter().flat_map(|time| {
            let (seconds, nanoseconds) = since_1970(time);
            [seconds.to_string(), nanoseconds.to_string()]
        });
        let label = platform::type_label(found.file_type()).to_owned();
        // Exact up to 9 petabytes.
        let size = found.len() as f64;
        let is_readonly = found.permissions().readonly();
        Ok(((label, size), (is_readonly, times.collect())))
    })
    .await
}

/// The seconds, and the nanoseconds after them, which are never below 0.
fn since_1970(time: SystemTime) -> (platform::Seconds, u32) {
    let (seconds, nanoseconds) = match time.duration_since(UNIX_EPOCH) {
        Ok(since) => (since.as_secs().cast_signed(), since.subsec_nanos()),
        Err(error) => {
            let before = error.duration();
            let seconds = -before.as_secs().cast_signed();
            match before.subsec_nanos() {
                0 => (seconds, 0),
                nanoseconds => (seconds - 1, 1_000_000_000 - nanoseconds),
            }
        }
    };
    (seconds as platform::Seconds, nanoseconds)
}

/// Makes a folder in one that is there.
pub async fn create_directory(path: &[u8]) -> Result<(), Error> {
    with_path(path, |path| fs::create_dir(path)).await
}

/// Removes an empty folder.
pub async fn remove_directory(path: &[u8]) -> Result<(), Error> {
    with_path(path, |path| fs::remove_dir(path)).await
}

/// What is in the folder: each name, and behind it what [`file_type`] says, but `link` for a link. The names are in order on Unix, and as the system
/// gives them elsewhere. It is one flat list, because `luau-vm` gives scripts no list of pairs.
pub async fn list_directory(path: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
    with_path(path, |path| {
        let mut names_and_types = Vec::new();
        for (name, label) in platform::entries(path)? {
            names_and_types.push(name);
            names_and_types.push(label.into());
        }
        Ok(names_and_types)
    })
    .await
}

/// Makes `link` a second name of the file `source`.
pub async fn link(source: &[u8], link: &[u8]) -> Result<(), Error> {
    with_paths(source, link, |source, link| fs::hard_link(source, link)).await
}

/// Makes a symbolic link that leads to `target`, seen from the folder of `link`.
pub async fn symlink(target: &[u8], link: &[u8]) -> Result<(), Error> {
    with_paths(target, link, platform::symlink).await
}

/// Copies what is in a file into `target`, which it makes if there is none. A file that is copied onto itself stays as it is.
///
/// On Unix, the target also gets the owner, if this program may give it away, all permissions and the time of the last reading. If
/// anything fails once the target is open, it is removed.
pub async fn copy(source: &[u8], target: &[u8]) -> Result<(), Error> {
    with_paths(source, target, platform::copy).await
}

async fn with_path<T: Send + 'static>(
    path: &[u8],
    ask: impl FnOnce(&Path) -> io::Result<T> + Send + 'static,
) -> Result<T, Error> {
    let path = path_of(path)?;
    on_a_thread(move || ask(&path)).await.map_err(Error::File)
}

async fn with_paths(
    path: &[u8],
    other: &[u8],
    ask: impl FnOnce(&Path, &Path) -> io::Result<()> + Send + 'static,
) -> Result<(), Error> {
    let (path, other) = (path_of(path)?, path_of(other)?);
    on_a_thread(move || ask(&path, &other))
        .await
        .map_err(Error::File)
}

async fn on_a_thread<T: Send + 'static>(
    ask: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let (sender, mut answer) = oneshot::channel();
    // Nothing cancels it once it has begun.
    let mut work = Some(move || {
        // Nobody waits any more if the script has ended.
        let _ = sender.send(catch_unwind(AssertUnwindSafe(ask)));
    });
    let answer = poll_fn(|context| {
        // First, so that the answer always wakes this. If it could be there before anybody waits for it, the order of what a script gets would be chance.
        let polled = Pin::new(&mut answer).poll(context);
        if let Some(work) = work.take() {
            drop(spawn_blocking(work));
        }
        polled
    });
    let answer = answer.await;
    let_others_first(Kind::File).await;
    match answer {
        Ok(answer) => answer.unwrap_or_else(|panic| resume_unwind(panic)),
        // The runtime has ended before it began.
        Err(_) => pending().await,
    }
}

/// More than any system takes: Windows 32,767 units of UTF-16, each up to three bytes here, and the others less.
const MAX_PATH_SIZE: usize = 128 << 10;

/// Without the end of a path that no system takes. The rest is too long as well, so the system says why, and a script cannot use up the memory.
fn path_of(bytes: &[u8]) -> Result<PathBuf, Error> {
    let end = if bytes.len() > MAX_PATH_SIZE {
        // Between two characters, which have four bytes at most. What is no text can end anywhere.
        let mut ends = (MAX_PATH_SIZE - 3..=MAX_PATH_SIZE).rev();
        ends.find(|&end| bytes[end] & 0xC0 != 0x80)
            .unwrap_or(MAX_PATH_SIZE)
    } else {
        bytes.len()
    };
    let path = os_text::from_bytes(&bytes[..end]).map(|path| PathBuf::from(path.into_owned()));
    path.ok_or_else(|| Error::File(io::ErrorKind::InvalidInput.into()))
}

/// As [`net_client::request`](crate::net_client::request), for the address of a file such as `file:///etc/hosts`. It is here because only who may read
/// files may do this.
pub async fn request_file(
    url: &[u8],
    method: &[u8],
    body: &[u8],
    headers: Vec<&[u8]>,
) -> Result<((Vec<u8>, u32), Vec<Vec<u8>>), Error> {
    net::client::check_file(url)?;
    net::client::request_any(url, method, body, &headers).await
}

/// As [`net_client::connect`](crate::net_client::connect), for the address of a file. There is never a connection, but the error says whether there is a file.
pub fn connect_file(url: &[u8], headers: Vec<&[u8]>) -> Result<usize, Error> {
    net::client::check_file(url)?;
    net::websocket::connect_any(url, &headers)
}

#[cfg(test)]
mod tests;
