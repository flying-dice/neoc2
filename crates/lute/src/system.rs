use std::{
    env,
    path::{self, Path},
    thread,
};

use crate::error::{Error, utf8_path};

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

/// The system's folder for temporary files, without a separator at its end unless it is a root, such as
/// `/` or `C:\`. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn temporary_directory() -> Result<String, Error> {
    utf8_path(&env::temp_dir()).map(without_trailing_separators)
}

fn without_trailing_separators(mut folder: String) -> String {
    let is_root = Path::new(&folder).parent().is_none();
    while !is_root && folder.ends_with(path::is_separator) {
        folder.pop();
    }
    folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_root_keeps_its_separator() {
        assert_eq!(without_trailing_separators("/shop/".into()), "/shop");
        assert_eq!(without_trailing_separators("/shop//".into()), "/shop");
        assert_eq!(without_trailing_separators("/shop".into()), "/shop");
        assert_eq!(without_trailing_separators("/".into()), "/");
        if cfg!(windows) {
            assert_eq!(without_trailing_separators(r"C:\shop\".into()), r"C:\shop");
            assert_eq!(without_trailing_separators(r"C:\".into()), r"C:\");
        }
    }
}
