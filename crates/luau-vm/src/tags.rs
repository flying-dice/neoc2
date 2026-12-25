//! What tells apart the userdata and light userdata of this crate, which scripts cannot make. Luau has a numbering for
//! each of the two.

use std::ffi::c_int;

/// Of userdata: a Rust value.
pub const OBJECT: c_int = 1;
/// Of userdata: a call that a worker has to answer.
pub const PENDING_CALL: c_int = 2;

/// Of light userdata: the integers of scripts.
pub const U64: c_int = 1;
pub const I64: c_int = 2;
/// The keys in Luau's registry with the metatables of objects.
pub const TYPE_KEY: c_int = 3;
/// The key in Luau's registry with the threshold for collecting.
pub const THRESHOLD_KEY: c_int = 4;
/// The key in Luau's registry with the metatables that have methods now.
pub const METHODS_KEY: c_int = 5;
