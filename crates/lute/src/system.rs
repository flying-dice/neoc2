use std::{
    env,
    path::{self, Path},
};

use crate::error::{Error, utf8_path};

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
