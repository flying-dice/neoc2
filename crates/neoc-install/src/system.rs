use neoc_module::files;

/// The system that this neoc runs on, by Rust's name for it, which also says which C library it needs.
pub const THIS: &str = env!("SYSTEM");

/// The name of the native module for a system, in a release.
pub fn asset(system: &str) -> String {
    let suffix = if system.contains("windows") {
        ".dll"
    } else if system.contains("apple") {
        ".dylib"
    } else {
        ".so"
    };
    format!("native-{system}{suffix}")
}

/// Whether a file at this path could be a native module on some system.
pub fn is_library(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    files::LIBRARIES
        .iter()
        .any(|library| name.eq_ignore_ascii_case(library))
}
