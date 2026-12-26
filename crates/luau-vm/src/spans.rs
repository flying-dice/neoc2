//! The durations and instants of Lute's `time`, as userdata.
//!
//! Each has two numbers in it, which a script cannot change. What scripts can do with one is in its metatable, which is written in Luau. The
//! tag tells the two kinds apart, and from all other userdata.

use std::ffi::c_int;

use luau_sys::*;

use crate::{
    state::{NativeFunction, raise},
    tags::userdata::{DURATION, INSTANT},
    vm::Offer,
};

const NANOSECONDS_PER_SECOND: f64 = 1e9;

#[derive(Clone, Copy)]
#[repr(C)]
struct Span {
    seconds: f64,
    /// On top of the seconds.
    nanoseconds: f64,
}

/// What Lute's `time` needs to make values of its two types. For a [`Module`](crate::Module).
///
/// - `new_duration(metatable, seconds, nanoseconds)` and `new_instant(metatable, seconds, nanoseconds)` make one.
/// - `parts_of_duration(value)` and `parts_of_instant(value)` return its seconds and nanoseconds, or `nil` if the value is something else.
///
/// The functions of [`task_functions`](crate::task_functions) take such a duration.
pub fn span_functions() -> Vec<Offer> {
    let function = |call| NativeFunction { call, resume: None };
    // SAFETY: any script may call these.
    unsafe {
        vec![
            Offer::without_integers(c"new_duration", function(new::<DURATION>)),
            Offer::without_integers(c"new_instant", function(new::<INSTANT>)),
            Offer::without_integers(c"parts_of_duration", function(parts::<DURATION>)),
            Offer::without_integers(c"parts_of_instant", function(parts::<INSTANT>)),
        ]
    }
}

unsafe extern "C-unwind" fn new<const TAG: c_int>(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values, and aligns the memory for any type of C.
    unsafe {
        if lua_type(l, 1) != LUA_TTABLE {
            raise(l, "the first argument must be a metatable");
        }
        let span = Span {
            seconds: luaL_checknumber(l, 2),
            nanoseconds: luaL_checknumber(l, 3),
        };
        lua_newuserdatatagged(l, size_of::<Span>(), TAG)
            .cast::<Span>()
            .write(span);
        lua_pushvalue(l, 1);
        lua_setmetatable(l, -2);
    }
    1
}

unsafe extern "C-unwind" fn parts<const TAG: c_int>(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values. The tag is one of `new`.
    unsafe {
        let Some(span) = read(l, 1, TAG) else {
            lua_pushnil(l);
            return 1;
        };
        lua_pushnumber(l, span.seconds);
        lua_pushnumber(l, span.nanoseconds);
    }
    2
}

/// Nothing if the value at this index is no duration.
///
/// # Safety
/// `l` must be running a call.
pub(crate) unsafe fn seconds_of_duration(l: *mut lua_State, index: c_int) -> Option<f64> {
    // SAFETY: as above.
    let span = unsafe { read(l, index, DURATION) }?;
    Some(span.seconds + span.nanoseconds / NANOSECONDS_PER_SECOND)
}

/// # Safety
/// `l` must be running a call. The tag must be one for which only [`new`] makes userdata.
unsafe fn read(l: *mut lua_State, index: c_int, tag: c_int) -> Option<Span> {
    // SAFETY: as above, so it points to a `Span`, or is null.
    unsafe { lua_touserdatatagged(l, index, tag).cast::<Span>().as_ref() }.copied()
}
