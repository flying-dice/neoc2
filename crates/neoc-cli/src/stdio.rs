//! What `@lute/io` needs: standard input and output, as bytes. It is here and not in the crate `lute`, because it shares stdout with what `print` leaves in
//! C's buffer, and both with the questions of `neoc`.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    io,
    panic::resume_unwind,
};

use luau_vm::{Module, Offer, TextError, lock_input, read_input};
use lute::order::{Kind, let_others_first};
use lute_library::nothing_in;
use neoc_disk::MAX_SOURCE_SIZE;
use tokio::task::spawn_blocking;

pub use output::finish_or_give_up;

use crate::program::as_lute_says;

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
    let result = spawn_blocking(read_input);
    let result = result.await;
    let_others_first(Kind::Input).await;
    let result = result.unwrap_or_else(|error| resume_unwind(error.into_panic()));
    let input = result.map_err(lute::Error::Stdin);
    as_lute_says(input.and_then(|input| input.ok_or(lute::Error::EndOfInput)))
}

/// All that comes in until the end, for `typeofModule`. As in Lute, the script does nothing else meanwhile, and what is behind a zero byte
/// is left out up to the end of the line, or of the 4095 bytes that C's `fgets` takes at once.
pub fn read_source() -> io::Result<Vec<u8>> {
    let stdin = lock_input();
    let mut source = Vec::new();
    while let Some(part) = stdin.read()? {
        if (source.len() + part.len()) as u64 > MAX_SOURCE_SIZE {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        source.try_reserve(part.len())?;
        source.extend(part);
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
