//! What belongs to the program that runs a script: how it ends.

#[cfg(unix)]
use std::ffi::c_int;
use std::io::{self, Write};

use luau_vm::{end_program, flush_output, release_native_libraries};

use crate::{errors, test};

/// The system ends a program that writes to a pipe after its reader is gone, such as `head`. Rust switches that off for each program. Without it, a script
/// that never stops printing would go on for ever.
#[cfg(unix)]
pub fn end_when_nobody_reads() {
    /// `SIG_DFL` on each system.
    const DEFAULT: usize = 0;

    unsafe extern "C" {
        /// With [`DEFAULT`], nothing of this program runs when the signal comes.
        safe fn signal(signal: c_int, handler: usize) -> usize;
    }

    signal(rustix::process::Signal::PIPE.as_raw(), DEFAULT);
}

pub fn exit(status: i32) {
    let status = test::status_at_exit(status);
    // This waits while the output is full, such as a pipe that nobody reads, also for what another VM is printing.
    flush_output();
    let _ = io::stdout().flush();
    // Who reads the errors can be waiting for the end of something that a library has open.
    release_native_libraries();
    errors::finish_or_give_up();
    end_program(status)
}
