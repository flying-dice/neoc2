//! Standard input and output, as bytes.

use std::io::{self, Read, Write};

use crate::error::Error;

/// Writes the texts to stdout, one right after the other, and all of them before it returns.
pub fn write(texts: Vec<&[u8]>) -> Result<(), Error> {
    let mut output = io::stdout().lock();
    texts
        .iter()
        .try_for_each(|text| output.write_all(text))
        .and_then(|()| output.flush())
        .map_err(Error::Stdout)
}

/// What one read of stdin gives, up to 64 KiB: a line from a terminal, and from a pipe or a file what is there. The next call
/// can give more. It waits until there is something. [`Error::EndOfInput`] if nothing will come any more.
pub fn read() -> Result<Vec<u8>, Error> {
    let mut input = vec![0; 1 << 16];
    let size = io::stdin().read(&mut input).map_err(Error::Stdin)?;
    if size == 0 {
        return Err(Error::EndOfInput);
    }
    input.truncate(size);
    Ok(input)
}
