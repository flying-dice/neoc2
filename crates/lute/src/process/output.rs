//! Reads what a program writes to stdout and to stderr, both at once, because the program waits if nobody reads one.

use std::io;

pub(super) use system::{Outputs, run_outside_tokio};

const SIZE_OF_PART: usize = 64 << 10;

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
        io::{self, PipeReader, Read},
        process::Command,
    };

    use rustix::{
        event::{PollFd, PollFlags, poll},
        io::Errno,
    };

    use super::{SIZE_OF_PART, add};

    /// The ends of the pipes of stdout and stderr where this program reads.
    pub(crate) struct Outputs([PipeReader; 2]);

    impl Outputs {
        /// Those of a program that is not started yet. They stay open as long as the command does.
        pub(crate) fn of(command: &mut Command) -> io::Result<Self> {
            let (stdout, writer) = io::pipe()?;
            command.stdout(writer);
            let (stderr, writer) = io::pipe()?;
            command.stderr(writer);
            Ok(Self([stdout, stderr]))
        }

        /// What comes from both until they are closed. An error as soon as one is longer than `size`, and then this has
        /// closed both, even if something that the program has started still writes.
        pub(crate) fn read(self, size: usize) -> io::Result<[Vec<u8>; 2]> {
            let mut both = [Vec::new(), Vec::new()];
            let mut part = vec![0; SIZE_OF_PART];
            let mut left: Vec<_> = self.0.into_iter().zip(&mut both).collect();
            while !left.is_empty() {
                let place = wait_for_one(&left)?;
                let (source, output) = &mut left[place];
                match source.read(&mut part) {
                    Ok(0) => drop(left.remove(place)),
                    Ok(read) => add(output, &part[..read], size)?,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
            drop(left);
            Ok(both)
        }
    }

    /// Any thread can wait here.
    pub(crate) fn run_outside_tokio<T>(run: impl FnOnce() -> T) -> io::Result<T> {
        Ok(run())
    }

    /// The place of one that has something to read or was closed.
    fn wait_for_one<T>(sources: &[(PipeReader, T)]) -> io::Result<usize> {
        let mut asked: Vec<_> = sources
            .iter()
            .map(|(source, _)| PollFd::new(source, PollFlags::IN))
            .collect();
        loop {
            match poll(&mut asked, None) {
                Err(Errno::INTR) => continue,
                result => result?,
            };
            let ready = asked.iter().position(|one| !one.revents().is_empty());
            if let Some(ready) = ready {
                return Ok(ready);
            }
        }
    }
}

/// Nothing safe ends a read that waits on a pipe of the standard library there. With `tokio` that works, but its pipes need
/// a name.
#[cfg(windows)]
mod system {
    use std::{fs::OpenOptions, io, panic::resume_unwind, process::Command, thread};

    use tokio::{
        io::AsyncReadExt,
        net::windows::named_pipe::{NamedPipeServer, ServerOptions},
        runtime::{Builder, Runtime},
    };

    use super::{SIZE_OF_PART, add};

    /// The ends of the pipes of stdout and stderr where this program reads.
    pub(crate) struct Outputs {
        // Before the runtime, which they need to the end.
        pipes: [NamedPipeServer; 2],
        runtime: Runtime,
    }

    impl Outputs {
        /// Those of a program that is not started yet. They stay open as long as the command does.
        pub(crate) fn of(command: &mut Command) -> io::Result<Self> {
            let runtime = Builder::new_current_thread().enable_io().build()?;
            let entered = runtime.enter();
            let (stdout, writer) = pipe()?;
            command.stdout(writer);
            let (stderr, writer) = pipe()?;
            command.stderr(writer);
            drop(entered);
            let pipes = [stdout, stderr];
            Ok(Self { pipes, runtime })
        }

        /// What comes from both until they are closed. An error as soon as one is longer than `size`, and then this has
        /// closed both, even if something that the program has started still writes.
        pub(crate) fn read(self, size: usize) -> io::Result<[Vec<u8>; 2]> {
            let Self { pipes, runtime } = self;
            let [stdout, stderr] = pipes.map(|pipe| read_to_end(pipe, size));
            let both = async { tokio::try_join!(stdout, stderr) };
            runtime.block_on(both).map(<[_; 2]>::from)
        }
    }

    /// Waits while another thread runs this. A thread that works for a `tokio` of the caller must not wait for [`Outputs`].
    pub(crate) fn run_outside_tokio<T: Send>(run: impl FnOnce() -> T + Send) -> io::Result<T> {
        thread::scope(|scope| {
            let thread = thread::Builder::new().spawn_scoped(scope, run)?;
            thread.join().or_else(|panic| resume_unwind(panic))
        })
    }

    /// A new pipe: the end to read from, and the one for the program.
    fn pipe() -> io::Result<(NamedPipeServer, std::fs::File)> {
        // Nobody else can guess it. Whoever could still finds no second place there.
        let mut name = [0; 16];
        getrandom::fill(&mut name).map_err(|error| io::Error::other(error.to_string()))?;
        let name = format!(r"\\.\pipe\lute-{:032x}", u128::from_ne_bytes(name));
        let reader = ServerOptions::new()
            .access_outbound(false)
            .first_pipe_instance(true)
            .max_instances(1)
            .create(&name)?;
        let writer = OpenOptions::new().write(true).open(&name)?;
        Ok((reader, writer))
    }

    async fn read_to_end(mut pipe: NamedPipeServer, size: usize) -> io::Result<Vec<u8>> {
        // The program has its end already, so this does not wait.
        pipe.connect().await?;
        let mut output = Vec::new();
        let mut part = vec![0; SIZE_OF_PART];
        loop {
            match pipe.read(&mut part).await {
                Ok(0) => return Ok(output),
                Ok(read) => add(&mut output, &part[..read], size)?,
                // That is how Windows tells that all others have closed it.
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Ok(output),
                Err(error) => return Err(error),
            }
        }
    }
}

/// Rust starts no programs there.
#[cfg(not(any(unix, windows)))]
mod system {
    use std::{io, process::Command};

    pub(crate) struct Outputs;

    impl Outputs {
        pub(crate) fn of(_: &mut Command) -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub(crate) fn read(self, _: usize) -> io::Result<[Vec<u8>; 2]> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    pub(crate) fn run_outside_tokio<T>(run: impl FnOnce() -> T) -> io::Result<T> {
        Ok(run())
    }
}
