//! What `@lute/io` needs: standard input and output, as bytes. It is here and not in the crate `lute`, because it shares stdout with what `print` leaves in
//! C's buffer, and both with the questions of `neoc`.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io::{self, Read},
    panic::resume_unwind,
    sync::{Mutex, MutexGuard, PoisonError},
};

use luau_vm::{Module, Offer, TextError};
use lute::order::{Kind, let_others_first};
use lute_library::nothing_in;
use tokio::task::spawn_blocking;

pub use output::finish_or_give_up;

use crate::{program::as_lute_says, start_directory::MAX_SOURCE_SIZE};

mod output;

pub const MODULE: Module = Module {
    functions: || {
        vec![
            Offer::new(c"start_to_write", start_to_write),
            Offer::new_async(c"written", written),
            // As in Lute, what comes next is lost if nobody waits for this any more.
            Offer::new_async(c"read", read),
            Offer::new(c"start_to_flush", || drop(output::write(b""))),
        ]
    },
    ..nothing_in(c"@neoc/stdio")
};

thread_local! {
    /// Those that [`written`] was not called for yet.
    static WRITING: RefCell<BTreeMap<u32, output::Writing>> = RefCell::default();
    static LAST_NUMBER: Cell<u32> = const { Cell::new(0) };
}

/// Gives a number for [`written`]. As in Lute, the text is on its way when this returns, whatever the script does next.
fn start_to_write(text: &[u8]) -> u32 {
    let number = LAST_NUMBER.get().wrapping_add(1);
    LAST_NUMBER.set(number);
    let writing = output::write(text);
    WRITING.with_borrow_mut(|all| all.insert(number, writing));
    number
}

/// Finishes once all of the text is written.
async fn written(number: u32) -> Result<(), TextError> {
    let writing = WRITING.with_borrow_mut(|all| all.remove(&number));
    let result = match writing {
        Some(writing) => writing.finish().await,
        None => Err(io::ErrorKind::NotFound.into()),
    };
    as_lute_says(result.map_err(lute::Error::Stdout))
}

/// What one read of stdin gives, up to 64 KiB: a line from a terminal, and from a pipe or a file what is there. It finishes once there is
/// something.
async fn read() -> Result<Vec<u8>, TextError> {
    // Nothing cancels it once it has begun, and nobody waits here if the runtime ends before.
    let result = spawn_blocking(|| {
        let _input = INPUT.lock().unwrap_or_else(PoisonError::into_inner);
        read_now()
    });
    let result = result.await;
    let_others_first(Kind::Input).await;
    as_lute_says(result.unwrap_or_else(|error| resume_unwind(error.into_panic())))
}

/// Whoever reads from stdin, or asks there.
static INPUT: Mutex<()> = Mutex::new(());

/// Keeps scripts from reading until this is dropped. Nothing if one does already, because it would get what is typed next.
pub fn reserve_input() -> Option<MutexGuard<'static, ()>> {
    INPUT.try_lock().ok()
}

/// All that comes in until the end, for `typeofModule`. As in Lute, the script does nothing else meanwhile, and what is behind a zero byte
/// is left out up to the end of the line, or of the 4095 bytes that C's `fgets` takes at once.
pub fn read_source() -> io::Result<Vec<u8>> {
    let _input = INPUT.lock().unwrap_or_else(PoisonError::into_inner);
    let mut source = Vec::new();
    loop {
        match read_now() {
            Ok(part) => {
                if (source.len() + part.len()) as u64 > MAX_SOURCE_SIZE {
                    return Err(io::ErrorKind::FileTooLarge.into());
                }
                source.try_reserve(part.len())?;
                source.extend(part);
            }
            Err(lute::Error::EndOfInput) => break,
            Err(lute::Error::Stdin(error)) => return Err(error),
            Err(error) => return Err(io::Error::other(error)),
        }
    }
    if source.contains(&0) {
        let lines = source.split_inclusive(|byte| *byte == b'\n');
        let parts = lines.flat_map(|line| line.chunks(4095));
        source = parts
            .flat_map(|part| part.iter().copied().take_while(|byte| *byte != 0))
            .collect();
    }
    Ok(source)
}

fn read_now() -> Result<Vec<u8>, lute::Error> {
    let mut input = vec![0; 1 << 16];
    let size = loop {
        match io::stdin().read(&mut input) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            #[cfg(unix)]
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                wait_for_input().map_err(lute::Error::Stdin)?;
            }
            result => break result.map_err(lute::Error::Stdin)?,
        }
    };
    if size == 0 {
        return Err(lute::Error::EndOfInput);
    }
    input.truncate(size);
    Ok(input)
}

/// Whoever starts `neoc` can have set stdin so that a read does not wait.
#[cfg(unix)]
fn wait_for_input() -> io::Result<()> {
    use rustix::{
        event::{PollFd, PollFlags, poll},
        io::Errno,
    };

    let stdin = io::stdin();
    match poll(&mut [PollFd::new(&stdin, PollFlags::IN)], None) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
