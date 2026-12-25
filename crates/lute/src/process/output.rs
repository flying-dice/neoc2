//! Reads what a program writes to stdout and to stderr, both at once, because the program waits if nobody reads one.

use std::io;

pub(super) use system::Outputs;

const SIZE_OF_PART: usize = 64 << 10;

fn append_within(output: &mut Vec<u8>, part: &[u8], max_size: usize) -> io::Result<()> {
    if part.len() > max_size - output.len() {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    output.try_reserve(part.len())?;
    output.extend(part);
    Ok(())
}

/// Runs this where it can wait for [`Outputs`], and waits for it. Here any thread can.
#[cfg(not(windows))]
pub(super) fn run_outside_tokio<T>(run: impl FnOnce() -> T) -> io::Result<T> {
    Ok(run())
}

/// Runs this where it can wait for [`Outputs`]: in another thread, because the caller's can work for a `tokio` already. The
/// caller's waits until it is done.
#[cfg(windows)]
pub(super) fn run_outside_tokio<T: Send>(run: impl FnOnce() -> T + Send) -> io::Result<T> {
    use std::{panic::resume_unwind, thread};

    thread::scope(|scope| {
        let thread = thread::Builder::new().spawn_scoped(scope, run)?;
        thread.join().or_else(|panic| resume_unwind(panic))
    })
}

#[cfg(unix)]
mod system {
    use std::{
        io::{self, PipeReader, Read},
        process::{Child, Command},
    };

    use rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        io::Errno,
    };

    use super::{SIZE_OF_PART, append_within};

    /// How often this looks whether the program has ended while something else still has its pipes.
    const TIME_BETWEEN_LOOKS: Timespec = Timespec {
        tv_sec: 0,
        tv_nsec: 50_000_000,
    };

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

        /// What comes from both until they are closed. An error as soon as one is longer than `max_size`, and then this has
        /// closed both, even if something that the program has started still writes.
        ///
        /// If the program ends before, the system forgets it at once. Otherwise something that it has left behind, which has the
        /// pipes too, would wait for ever if it waits for the program to be gone.
        pub(crate) fn read(self, max_size: usize, program: &mut Child) -> io::Result<[Vec<u8>; 2]> {
            let mut both = [Vec::new(), Vec::new()];
            let mut part = vec![0; SIZE_OF_PART];
            let mut left = self.0.into_iter().zip(&mut both).collect();
            while !Vec::is_empty(&left) {
                read_part(&mut left, &mut part, max_size, program)?;
            }
            drop(left);
            Ok(both)
        }
    }

    /// Waits until one of them has something, and adds that to its output. One that was closed is gone then.
    fn read_part(
        left: &mut Vec<(PipeReader, &mut Vec<u8>)>,
        part: &mut [u8],
        max_size: usize,
        program: &mut Child,
    ) -> io::Result<()> {
        let place = wait_for_one(left, program)?;
        let (source, output) = &mut left[place];
        match source.read(part) {
            Ok(0) => drop(left.remove(place)),
            Ok(read) => {
                append_within(output, &part[..read], max_size)?;
                // The other is first now. Otherwise it would wait for as long as this one always has something.
                left.rotate_left(place + 1);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
        Ok(())
    }

    /// The place of the first one that has something to read or was closed.
    fn wait_for_one<T>(sources: &[(PipeReader, T)], program: &mut Child) -> io::Result<usize> {
        let mut asked: Vec<_> = sources
            .iter()
            .map(|(source, _)| PollFd::new(source, PollFlags::IN))
            .collect();
        loop {
            // Once it has ended, this only gives the status again.
            let has_ended = program.try_wait()?.is_some();
            let longest = (!has_ended).then_some(&TIME_BETWEEN_LOOKS);
            match poll(&mut asked, longest) {
                Err(Errno::INTR) => continue,
                result => result?,
            };
            let ready = asked.iter().position(|one| !one.revents().is_empty());
            if let Some(ready) = ready {
                return Ok(ready);
            }
        }
    }

    #[test]
    fn two_that_always_have_something_take_turns() {
        use std::io::Write;

        let mut program = Command::new("true").spawn().unwrap();
        let pipes = [(); 2].map(|()| {
            let (reader, mut writer) = io::pipe().unwrap();
            writer.write_all(b"pears").unwrap();
            (reader, writer)
        });
        let mut both = [Vec::new(), Vec::new()];
        let readers = pipes.iter().map(|(reader, _)| reader.try_clone().unwrap());
        let mut left = readers.zip(&mut both).collect();
        for _ in 0..4 {
            read_part(&mut left, &mut [0], 5, &mut program).unwrap();
        }
        assert_eq!(both, [b"pe", b"pe"]);
        program.wait().unwrap();
    }
}

/// Nothing safe ends a read that waits on a pipe of the standard library there. With `tokio` that works, but its pipes need
/// a name.
#[cfg(windows)]
mod system {
    use std::{
        fs::OpenOptions,
        io,
        process::{Child, Command},
    };

    use tokio::{
        io::AsyncReadExt,
        net::windows::named_pipe::{NamedPipeServer, ServerOptions},
        runtime::{Builder, Runtime},
    };

    use super::{SIZE_OF_PART, append_within};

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
            let (stdout, writer) = runtime.block_on(pipe())?;
            command.stdout(writer);
            let (stderr, writer) = runtime.block_on(pipe())?;
            command.stderr(writer);
            let pipes = [stdout, stderr];
            Ok(Self { pipes, runtime })
        }

        /// What comes from both until they are closed. An error as soon as one is longer than `max_size`, and then this has
        /// closed both, even if something that the program has started still writes.
        ///
        /// Windows lists no program that has ended, so nobody has to wait for this one meanwhile.
        pub(crate) fn read(self, max_size: usize, _: &mut Child) -> io::Result<[Vec<u8>; 2]> {
            let Self { pipes, runtime } = self;
            let [stdout, stderr] = pipes.map(|pipe| read_to_end(pipe, max_size));
            let both = async { tokio::try_join!(stdout, stderr) };
            runtime.block_on(both).map(<[_; 2]>::from)
        }
    }

    /// A new pipe: the end to read from, and the one for the program.
    async fn pipe() -> io::Result<(NamedPipeServer, std::fs::File)> {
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
        // This does not wait, because the other end is open. Once a program has closed it, it would be an error.
        reader.connect().await?;
        Ok((reader, writer))
    }

    async fn read_to_end(mut pipe: NamedPipeServer, max_size: usize) -> io::Result<Vec<u8>> {
        let mut output = Vec::new();
        let mut part = vec![0; SIZE_OF_PART];
        loop {
            match pipe.read(&mut part).await {
                Ok(0) => return Ok(output),
                Ok(read) => append_within(&mut output, &part[..read], max_size)?,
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
    use std::{
        io,
        process::{Child, Command},
    };

    pub(crate) struct Outputs;

    impl Outputs {
        pub(crate) fn of(_: &mut Command) -> io::Result<Self> {
            Err(io::ErrorKind::Unsupported.into())
        }

        pub(crate) fn read(self, _: usize, _: &mut Child) -> io::Result<[Vec<u8>; 2]> {
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}
