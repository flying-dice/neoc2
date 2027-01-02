//! The names of the files of a native module, for the programs that install and load one.

use std::env::consts::DLL_SUFFIX;

/// Has the Luau types of the functions. Scripts load this file, and get the library next to it instead.
pub const TYPES: &str = "native.luau";

/// Says where the library is, while its author works on it: cargo builds it elsewhere, under another name. It has the path, from this file's
/// folder. An installed package has the library itself, and this counts for nothing there.
pub const LOCATION: &str = "native.library";

/// The library, by its name on each system.
pub const LIBRARIES: [&str; 3] = ["native.so", "native.dylib", "native.dll"];

/// The name of the library on this system.
pub fn library() -> String {
    format!("native{DLL_SUFFIX}")
}

/// Tells types from others, by what is in their file: FNV-1a with 64 bits, as it is the same for every version of Rust. It finds a mistake,
/// and nobody who wants to deceive.
pub fn number_of_types(text: &[u8]) -> u64 {
    let add = |number: u64, byte: &u8| (number ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    text.iter().fold(0xcbf2_9ce4_8422_2325, add)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From the description of the algorithm.
    #[test]
    fn the_number_is_that_of_every_version() {
        assert_eq!(number_of_types(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(number_of_types(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(number_of_types(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
