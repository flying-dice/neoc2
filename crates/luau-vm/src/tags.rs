//! What tells apart the userdata and light userdata of this crate, which scripts cannot make. Luau has a numbering for
//! each of the two, and in each, all numbers must differ.

pub mod userdata {
    use std::ffi::c_int;

    /// A Rust value.
    pub const OBJECT: c_int = 1;
    /// A call from another VM.
    pub const CALL: c_int = 2;
    /// The durations of Lute's `time`.
    pub const DURATION: c_int = 3;
    /// Its instants.
    pub const INSTANT: c_int = 4;
    /// The hash functions of its `crypto`.
    pub const HASH: c_int = 5;
}

pub mod light {
    use std::ffi::c_int;

    /// The integers of scripts.
    pub const U64: c_int = 1;
    pub const I64: c_int = 2;
    /// The keys in Luau's registry with the metatables of objects.
    pub const TYPE_KEY: c_int = 3;
    /// The key in Luau's registry with the threshold for collecting.
    pub const THRESHOLD_KEY: c_int = 4;
    /// The key in Luau's registry with the metatables that have methods now.
    pub const METHODS_KEY: c_int = 5;
    /// The key in Luau's registry with the navigator, and the navigator itself.
    pub const NAVIGATOR_KEY: c_int = 6;
    /// The keys in Luau's registry with the metatables of the objects of native modules.
    pub const NATIVE_TYPE_KEY: c_int = 7;
}
