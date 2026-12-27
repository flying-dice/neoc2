//! What a program writes to stdout and to stderr, both read at once, because the program waits if nobody reads one.

use std::{future, io, process::ExitStatus, time::Duration};

use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Child,
    time::timeout,
};

use crate::error::Error;

const SIZE_OF_PART: usize = 64 << 10;

/// How long a pipe may give nothing after the program has ended until what is left in it counts as read. Usually it is closed at once. If another
/// program has it too, only Windows needs this time, where another thread reads.
const LONGEST_SILENCE: Duration = Duration::from_millis(100);

/// No less than what a pipe holds. Whatever comes behind that after the end of the program is not from it.
const LARGEST_PIPE: usize = 1 << 20;

/// How the program has ended, and what it has written to stdout and stderr, which must be piped. As in Lute, this does not wait for others that have the
/// pipes too. If one output is longer than `max_size`, that is an error at once, and the program is ended.
pub(super) async fn output_of(
    mut program: Child,
    max_size: usize,
) -> Result<(ExitStatus, [Vec<u8>; 2]), Error> {
    let mut stdout = Output::of(program.stdout.take());
    let mut stderr = Output::of(program.stderr.take());
    let both = async {
        tokio::try_join!(stdout.read_to_end(max_size), stderr.read_to_end(max_size))?;
        future::pending::<io::Result<ExitStatus>>().await
    };
    let status = tokio::select! {
        status = program.wait() => status.map_err(Error::Waiting)?,
        failed = both => failed.map_err(Error::ProgramOutput)?,
    };
    let rest = tokio::try_join!(stdout.read_rest(max_size), stderr.read_rest(max_size));
    rest.map_err(Error::ProgramOutput)?;
    Ok((status, [stdout.text, stderr.text]))
}

struct Output<T> {
    /// Nothing once it was closed.
    pipe: Option<T>,
    text: Vec<u8>,
    part: Vec<u8>,
}

impl<T: AsyncRead + Unpin> Output<T> {
    fn of(pipe: Option<T>) -> Self {
        Self {
            pipe,
            text: Vec::new(),
            part: vec![0; SIZE_OF_PART],
        }
    }

    /// Loses nothing if it is dropped before it has finished.
    async fn read_to_end(&mut self, max_size: usize) -> io::Result<()> {
        while self.read_part(max_size).await? > 0 {}
        Ok(())
    }

    /// What is left after the end of the program.
    async fn read_rest(&mut self, max_size: usize) -> io::Result<()> {
        let mut size = 0;
        while size < LARGEST_PIPE {
            match timeout(LONGEST_SILENCE, self.read_part(max_size)).await {
                Ok(Ok(0)) | Err(_) => break,
                Ok(read) => size += read?,
            }
        }
        Ok(())
    }

    /// How many bytes came, or 0 at the end.
    async fn read_part(&mut self, max_size: usize) -> io::Result<usize> {
        let Some(pipe) = &mut self.pipe else {
            return Ok(0);
        };
        let size = pipe.read(&mut self.part).await?;
        if size == 0 {
            self.pipe = None;
        }
        if size > max_size - self.text.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.text.try_reserve(size)?;
        self.text.extend(&self.part[..size]);
        Ok(size)
    }
}
