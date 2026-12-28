#[cfg(not(unix))]
use std::env;
use std::path;

#[cfg(windows)]
use crate::os_text;
use crate::{environment, error::Error};

#[cfg(target_os = "linux")]
use linux as computer;
#[cfg(not(target_os = "linux"))]
use not_linux as computer;

pub use computer::{free_memory, host_name, processors, thread_count, total_memory, uptime};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod not_linux;

/// The system's name for itself: what `uname` gives on Unix, and `Windows_NT` on Windows.
pub fn operating_system() -> Vec<u8> {
    #[cfg(unix)]
    return rustix::system::uname().sysname().to_bytes().to_owned();
    #[cfg(not(unix))]
    return b"Windows_NT".to_vec();
}

/// What the system calls its processor: what `uname` gives on Unix. On Windows these are the names of libuv, which has none for ARM64.
pub fn architecture() -> Vec<u8> {
    #[cfg(unix)]
    return rustix::system::uname().machine().to_bytes().to_owned();
    #[cfg(not(unix))]
    return match env::consts::ARCH {
        "x86" => b"i686".to_vec(),
        "x86_64" => b"x86_64".to_vec(),
        _ => b"unknown".to_vec(),
    };
}

/// The folder for temporary files: what the variables say, or else the system. It is without a separator at its end unless it is a root, such as
/// `/` or `C:\`.
#[cfg(not(windows))]
pub fn temporary_directory() -> Result<Vec<u8>, Error> {
    let folder = first_variable(&["TMPDIR", "TMP", "TEMP", "TEMPDIR"])?;
    Ok(without_trailing_separator(
        folder.unwrap_or_else(|| b"/tmp".to_vec()),
    ))
}

/// The same. By the rules of the system for `GetTempPathW`, but with what a script has changed.
#[cfg(windows)]
pub fn temporary_directory() -> Result<Vec<u8>, Error> {
    let folder = first_variable(&["TMP", "TEMP", "USERPROFILE", "SystemRoot"])?;
    let folder = folder.as_deref().and_then(os_text::from_bytes);
    let folder = folder.map_or_else(env::temp_dir, |folder| folder.into_owned().into());
    let folder = path::absolute(folder).map_err(Error::TemporaryDirectory)?;
    Ok(without_trailing_separator(os_text::into_bytes(
        folder.into(),
    )))
}

/// The value of the first of these that is there. An empty one counts on Unix only.
fn first_variable(names: &[&str]) -> Result<Option<Vec<u8>>, Error> {
    for name in names {
        let value = environment::get(name.as_bytes())?;
        if value
            .as_ref()
            .is_some_and(|value| cfg!(unix) || !value.is_empty())
        {
            return Ok(value);
        }
    }
    Ok(None)
}

/// As in Lute, only without the last one.
fn without_trailing_separator(mut folder: Vec<u8>) -> Vec<u8> {
    let is_root = matches!(folder[..], [_]) || cfg!(windows) && matches!(folder[..], [_, b':', _]);
    if !is_root
        && folder
            .last()
            .is_some_and(|&byte| path::is_separator(byte.into()))
    {
        folder.pop();
    }
    folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_root_keeps_its_separator() {
        let without = |folder: &str| {
            let folder = without_trailing_separator(folder.into());
            String::from_utf8(folder).unwrap()
        };
        for (folder, expected) in [
            ("/shop/", "/shop"),
            ("/shop//", "/shop/"),
            ("/shop", "/shop"),
            ("/", "/"),
        ] {
            assert_eq!(without(folder), expected);
        }
        if cfg!(windows) {
            assert_eq!(without(r"C:\shop\"), r"C:\shop");
            assert_eq!(without(r"C:\"), r"C:\");
        }
    }
}
