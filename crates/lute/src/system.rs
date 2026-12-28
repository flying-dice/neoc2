use std::{env, path, thread};

#[cfg(windows)]
use crate::os_text;
use crate::{environment, error::Error};

/// The system's name for itself: what `uname` gives on Linux and macOS, `Windows_NT` on Windows, and
/// Rust's name for any other.
pub fn operating_system() -> String {
    let name = match env::consts::OS {
        "linux" => "Linux",
        "macos" => "Darwin",
        "windows" => "Windows_NT",
        other => other,
    };
    name.to_owned()
}

/// The processor that this program was built for, by Rust's name for it, but `arm64` on a Mac with Apple's own.
/// The system can have another one, if it emulates this.
pub fn architecture() -> String {
    let name = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => "arm64",
        (_, other) => other,
    };
    name.to_owned()
}

/// About how many threads can run at once, as the system estimates it, or 1 if it does not say.
pub fn thread_count() -> u32 {
    let count = thread::available_parallelism().map_or(1, usize::from);
    count.try_into().unwrap_or(u32::MAX)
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
