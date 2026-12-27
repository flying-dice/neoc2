//! Standard input and output, as bytes.

use std::{
    io::{self, Read, Write},
    panic::resume_unwind,
};

use tokio::task::{spawn_blocking, yield_now};

use crate::error::Error;

/// Writes the text to stdout, and all of it before it returns. Lute does the same if nobody has to read some of it first.
pub fn write(text: &[u8]) -> Result<(), Error> {
    let mut output = io::stdout().lock();
    let written = output.write_all(text).and_then(|()| output.flush());
    written.map_err(Error::Stdout)
}

/// Finishes when the other tasks of the script have had a turn. In Lute, a script waits for that after [`write`].
pub async fn give_way() {
    yield_now().await;
}

/// What one read of stdin gives, up to 64 KiB: a line from a terminal, and from a pipe or a file what is there. The next call
/// can give more. It finishes once there is something. [`Error::EndOfInput`] if nothing will come any more. It needs tokio around it.
///
/// As in Lute, what comes next is lost if nobody waits for this any more.
pub async fn read() -> Result<Vec<u8>, Error> {
    // Nothing cancels it once it has begun, and nobody waits here if the runtime ends before.
    spawn_blocking(read_now)
        .await
        .unwrap_or_else(|error| resume_unwind(error.into_panic()))
}

fn read_now() -> Result<Vec<u8>, Error> {
    let mut input = vec![0; 1 << 16];
    let size = io::stdin().read(&mut input).map_err(Error::Stdin)?;
    if size == 0 {
        return Err(Error::EndOfInput);
    }
    input.truncate(size);
    Ok(input)
}
