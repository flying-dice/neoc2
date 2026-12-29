//! Runs a program at a terminal of its own, for `terminal.rs` and `features.rs`.

use std::{
    ffi::CString,
    fs::File,
    io::Read,
    process::{Command, ExitStatus},
};

use rustix::{
    fs::{Mode, OFlags},
    pty,
    termios::{Winsize, tcsetwinsize},
};

/// Enough rows for all questions, and columns for all lines.
pub const SCREEN: (u16, u16) = (50, 1000);

/// Runs this command at a terminal of this size, in rows and columns, and calls `react` with all that the terminal has
/// shown each time that there is more. What that writes to the terminal is typed. Returns what the terminal showed in the
/// end, and how the program ended.
pub fn talk(
    mut command: Command,
    (rows, columns): (u16, u16),
    mut react: impl FnMut(&[u8], &mut File),
) -> (String, ExitStatus) {
    let (mut controller, path) = open_terminal();
    let terminal = rustix::fs::open(
        path,
        OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .unwrap();
    let terminal = File::from(terminal);
    let size = Winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(&terminal, size).unwrap();

    command
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal);
    let mut child = command.spawn().unwrap();
    // The command holds the terminal open, and the end of the output would never come.
    drop(command);

    let mut shown = Vec::new();
    let mut part = [0; 1024];
    // Linux reports the end as an error.
    while let Ok(size @ 1..) = controller.read(&mut part) {
        shown.extend(&part[..size]);
        react(&shown, &mut controller);
    }
    let status = child.wait().unwrap();
    (String::from_utf8(shown).unwrap(), status)
}

/// The end of a new terminal that types and sees what is shown, and the path of the other one.
pub fn open_terminal() -> (File, CString) {
    let controller = pty::openpt(pty::OpenptFlags::RDWR | pty::OpenptFlags::NOCTTY).unwrap();
    pty::grantpt(&controller).unwrap();
    pty::unlockpt(&controller).unwrap();
    let path = pty::ptsname(&controller, Vec::new()).unwrap();
    (File::from(controller), path)
}
