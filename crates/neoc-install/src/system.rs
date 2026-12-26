use std::env::consts::DLL_SUFFIX;

/// The system that this neoc runs on, by Rust's name for it, which also says which C library it needs.
pub const THIS: &str = env!("SYSTEM");

/// The file of a package with the Luau types of its native module. The module is installed next to it.
pub const TYPES: &str = "native.luau";

/// The name of the native module once it is installed.
pub fn library() -> String {
    format!("native{DLL_SUFFIX}")
}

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
