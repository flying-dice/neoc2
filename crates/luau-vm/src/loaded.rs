//! The names of sources that a script has loaded itself. It can choose the name of any file, so a place with such a name does not say whose code is there.

use std::{
    ffi::{CStr, c_int},
    mem::MaybeUninit,
};

use luau_sys::*;

/// The key in Luau's registry for a table with the names as errors show them, and their number at 1. Once there are too many it is `true`, which stands for
/// every name.
const NAMES: &CStr = c"neoc.loaded";

/// So that a script that loads source again and again does not fill its memory with names.
const MAX_NAMES: f64 = 1000.0;

/// For `lua_getinfo`, which else gets a level.
const FUNCTION_ON_TOP: c_int = -1;

/// Remembers the name of the loaded function on top, as errors show it, for as long as the VM lives, because such a function can run at any time
/// from now on.
///
/// # Safety
/// `l` must be running a call, with room for a few values and the loaded function on top.
pub(crate) unsafe fn remember(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        let mut function = MaybeUninit::<lua_Debug>::zeroed();
        lua_getinfo(l, FUNCTION_ON_TOP, c"s".as_ptr(), function.as_mut_ptr());
        let name = function.assume_init_ref().short_src;
        let top = lua_gettop(l);
        match lua_getfield(l, LUA_REGISTRYINDEX, NAMES.as_ptr()) {
            LUA_TTABLE => {}
            LUA_TBOOLEAN => return lua_settop(l, top),
            _ => {
                lua_createtable(l, 1, 1);
                lua_pushnumber(l, 0.0);
                lua_rawseti(l, -2, 1);
                lua_pushvalue(l, -1);
                lua_setfield(l, LUA_REGISTRYINDEX, NAMES.as_ptr());
            }
        }
        let names = lua_gettop(l);
        if lua_getfield(l, names, name) == LUA_TNIL {
            lua_rawgeti(l, names, 1);
            let count = luaL_checknumber(l, -1) + 1.0;
            if count > MAX_NAMES {
                lua_pushboolean(l, 1);
                lua_setfield(l, LUA_REGISTRYINDEX, NAMES.as_ptr());
            } else {
                lua_pushnumber(l, count);
                lua_rawseti(l, names, 1);
                lua_pushboolean(l, 1);
                lua_setfield(l, names, name);
            }
        }
        lua_settop(l, top);
    }
}

/// Whether the script or module that has called the running `require` can be a source that a script has loaded. Like Luau's library, this leaves out
/// functions in C, such as `pcall`. If there is nothing else, nobody knows whose call it is, so it can be.
///
/// # Safety
/// `l` must be running `require`, with room for a few values.
pub(crate) unsafe fn is_maybe_requirer(l: *mut lua_State) -> bool {
    for level in 1.. {
        let mut function = MaybeUninit::<lua_Debug>::zeroed();
        // SAFETY: as above. If there is such a level, Luau fills in `what`, which ends with a zero.
        unsafe {
            if lua_getinfo(l, level, c"s".as_ptr(), function.as_mut_ptr()) == 0 {
                break;
            }
            if CStr::from_ptr(function.assume_init_ref().what) != c"C" {
                return is_maybe_at(l, level);
            }
        }
    }
    true
}

/// Whether the function at this level can be from a source that a script has loaded.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
pub(crate) unsafe fn is_maybe_at(l: *mut lua_State, level: c_int) -> bool {
    // SAFETY: as above.
    unsafe {
        let mut function = MaybeUninit::<lua_Debug>::zeroed();
        if lua_getinfo(l, level, c"s".as_ptr(), function.as_mut_ptr()) == 0 {
            return false;
        }
        let top = lua_gettop(l);
        let is_known = match lua_getfield(l, LUA_REGISTRYINDEX, NAMES.as_ptr()) {
            LUA_TBOOLEAN => true,
            LUA_TTABLE => lua_getfield(l, -1, function.assume_init_ref().short_src) != LUA_TNIL,
            _ => false,
        };
        lua_settop(l, top);
        is_known
    }
}
