//! The names of the files of a native module, for the programs that install and load one.

use std::env::consts::DLL_SUFFIX;

/// Has the Luau types of the functions. Scripts load this file, and get the library next to it instead.
pub const TYPES: &str = "native.luau";

/// The library, by its name on each system.
pub const LIBRARIES: [&str; 3] = ["native.so", "native.dylib", "native.dll"];

/// The name of the library on this system.
pub fn library() -> String {
    format!("native{DLL_SUFFIX}")
}
