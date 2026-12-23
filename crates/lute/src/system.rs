use std::{env, thread};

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

/// The system's name for its processors, as `uname` gives it on Linux and macOS.
pub fn architecture() -> String {
    let name = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => "arm64",
        (_, other) => other,
    };
    name.to_owned()
}

/// How many threads can run at once, or 1 if the system does not say.
pub fn thread_count() -> u32 {
    let count = thread::available_parallelism().map_or(1, usize::from);
    count.try_into().unwrap_or(u32::MAX)
}

/// The system's folder for temporary files, without a `/` or `\` at its end unless it is the root. What is
/// not UTF-8 in it becomes the character `U+FFFD`.
pub fn temporary_directory() -> String {
    let path = env::temp_dir().to_string_lossy().into_owned();
    match path.strip_suffix(['/', '\\']) {
        Some(shorter) if !shorter.is_empty() => shorter.to_owned(),
        _ => path,
    }
}
