//! What a program writes to stdout and to stderr, both read at once, because the program waits if nobody reads one.

use std::{future, io, process::ExitStatus};

use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Child,
};

use crate::error::Error;

const SIZE_OF_PART: usize = 64 << 10;

/// How long after the end of the program what it has left in its pipes can take to arrive. Only for Windows, where another thread reads them. If another program has
/// them too, this always passes.
#[cfg(windows)]
const TIME_FOR_REST: std::time::Duration = std::time::Duration::from_millis(100);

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
    #[cfg(windows)]
    let rest = async {
        let both =
            async { tokio::try_join!(stdout.read_to_end(max_size), stderr.read_to_end(max_size)) };
        tokio::time::timeout(TIME_FOR_REST, both)
            .await
            .unwrap_or(Ok(((), ())))
    }
    .await;
    #[cfg(unix)]
    let rest = (stdout.read_rest(max_size)).and_then(|()| stderr.read_rest(max_size));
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

    /// How many bytes came, or 0 at the end.
    async fn read_part(&mut self, max_size: usize) -> io::Result<usize> {
        let Some(pipe) = &mut self.pipe else {
            return Ok(0);
        };
        let size = pipe.read(&mut self.part).await?;
        if size == 0 {
            self.pipe = None;
        }
        self.keep_part(size, max_size)?;
        Ok(size)
    }
}

impl<T> Output<T> {
    fn keep_part(&mut self, size: usize, max_size: usize) -> io::Result<()> {
        if size > max_size - self.text.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.text.try_reserve(size)?;
        self.text.extend(&self.part[..size]);
        Ok(())
    }
}

#[cfg(unix)]
impl<T: std::os::fd::AsFd> Output<T> {
    /// What the pipe holds now. After the end of the program that is all it has left, and what comes later is from others that have the pipe too.
    fn read_rest(&mut self, max_size: usize) -> io::Result<()> {
        use rustix::io::{Errno, ioctl_fionread, read};

        let Some(pipe) = self.pipe.take() else {
            return Ok(());
        };
        let mut left = ioctl_fionread(&pipe)?;
        while left > 0 {
            let end = left.min(SIZE_OF_PART as u64) as usize;
            match read(&pipe, &mut self.part[..end]) {
                Ok(0) | Err(Errno::AGAIN) => break,
                Ok(size) => {
                    self.keep_part(size, max_size)?;
                    left -= size as u64;
                }
                Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}
