//! The names of the files of a native module, for the programs that install and load one.

use std::env::consts::DLL_SUFFIX;

/// Has the Luau types of the functions. Scripts load this file, and get the library next to it instead.
pub const TYPES: &str = "native.luau";

/// Says where the library is, while its author works on it: cargo builds it elsewhere, under another name. The first line is the path, from
/// this file's folder. The second is the number of the [types](crate::interface::TYPES_ENTRY), with 16 hexadecimal digits. An installed package
/// has the library itself, and this counts for nothing there.
pub const LOCATION: &str = "native.library";

/// The library, by its name on each system.
pub const LIBRARIES: [&str; 3] = ["native.so", "native.dylib", "native.dll"];

/// The name of the library on this system.
pub fn library() -> String {
    format!("native{DLL_SUFFIX}")
}
