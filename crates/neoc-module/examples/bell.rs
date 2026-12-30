//! A package that acts on the program which runs it: it writes behind what `print` has printed, ends the program, and takes the script's
//! arguments. `bell.luau` beside this file is what scripts load, and `bell-native.luau` has the types.
//!
//! Limits: it relies on sharing the C library with the host, which has `print` queue its text there. It cannot see what another installed
//! library still has queued, so that is lost or comes late. And it cannot find the script's arguments by itself: the script passes them.

use std::{
    ffi::{c_int, c_void},
    io::{self, Write},
    ptr,
};

use neoc_module::{Coded, Module};

unsafe extern "C" {
    /// With a null pointer, writes out what every stream of the C library has queued.
    fn fflush(stream: *mut c_void) -> c_int;
    /// Ends the program without writing out what is queued anywhere.
    fn _exit(status: c_int) -> !;
}

fn flush_c_streams() {
    // SAFETY: C allows a null pointer here. A failure leaves nothing to do.
    unsafe { fflush(ptr::null_mut()) };
}

/// Writes the text behind what `print` has printed.
fn ring(text: &str) -> Result<(), Coded> {
    flush_c_streams();
    let mut stdout = io::stdout();
    let written = stdout.write_all(text.as_bytes());
    let written = written.and_then(|()| stdout.flush());
    written.map_err(|error| Coded::new(&error, "write"))
}

/// Ends the program with this status. No VM is closed, and nothing that waits goes on.
fn leave(status: i32) {
    flush_c_streams();
    // SAFETY: any thread may call this.
    unsafe { _exit(status) }
}

neoc_module::export!(|| Module::new()
    .function("ring", ring)
    .function("leave", leave));
