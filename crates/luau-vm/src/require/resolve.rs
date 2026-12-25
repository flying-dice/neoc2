//! Finds the file that a `require` in some script would load, and does not load it.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr,
};

use luau_sys::*;

use super::{Navigator, configure, path_of, start, with_navigator, write_name};
use crate::state::{bytes_at, raise};

/// Where the VM keeps Luau's function for this. Scripts cannot get at it.
const RESOLVE: &CStr = c"luau-vm.resolve";

/// Where the VM keeps the pointer to the navigator, for [`read_file`]. Scripts cannot get at it.
const NAVIGATOR: &CStr = c"luau-vm.navigator";

/// Luau's library caches these with the modules, whose keys start with a `@` or a `=`.
const CACHE_PREFIX: &[u8] = b"resolved ";

/// # Safety
/// As for [`push_require`](super::push_require).
pub(crate) unsafe fn add_resolve(l: *mut lua_State, navigator: *mut Navigator) {
    // SAFETY: as above.
    unsafe {
        luarequire_pushproxyrequire(l, configure_to_resolve, navigator.cast());
        lua_setfield(l, LUA_REGISTRYINDEX, RESOLVE.as_ptr());
        lua_pushlightuserdatatagged(l, navigator.cast(), 0);
        lua_setfield(l, LUA_REGISTRYINDEX, NAVIGATOR.as_ptr());
    }
}

/// For scripts to call, with what is given to `require`, and with the name of the script that does so, such as
/// `@/shop/main.luau`. Returns the path of the file, or the name of a Rust module.
pub(crate) unsafe extern "C-unwind" fn resolve_module(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, so there is room for the few values pushed here.
    unsafe {
        // Here and not only in Luau's function, so that an error names this one.
        luaL_checklstring(l, 1, ptr::null_mut());
        luaL_checklstring(l, 2, ptr::null_mut());
        // Luau's library reads the name up to a zero byte, which could be the one of another script.
        if bytes_at(l, 2).contains(&0) {
            raise(l, "the name of a script cannot have a zero byte");
        }
        if lua_getfield(l, LUA_REGISTRYINDEX, RESOLVE.as_ptr()) != LUA_TFUNCTION {
            raise(l, "there is no `require` here");
        }
        lua_pushvalue(l, 1);
        lua_pushvalue(l, 2);
        lua_call(l, 2, 1);
    }
    1
}

/// For scripts to call with the path of a file, as [`resolve_module`] returns it. Returns what is in it, or nil if it
/// cannot be read.
pub(crate) unsafe extern "C-unwind" fn read_file(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, so there is room for the few values pushed here. The navigator lives as long as the
    // VM, and nothing here calls Luau while it is in use.
    unsafe {
        let path = CStr::from_ptr(luaL_checklstring(l, 1, ptr::null_mut()));
        lua_getfield(l, LUA_REGISTRYINDEX, NAVIGATOR.as_ptr());
        let navigator = lua_touserdata(l, -1);
        if navigator.is_null() {
            raise(l, "there is no `require` here");
        }
        let read = |navigator: &mut Navigator| navigator.read(&path_of(path)?);
        match with_navigator(navigator, read) {
            Some(contents) => lua_pushlstring(l, contents.as_ptr().cast(), contents.len()),
            None => lua_pushnil(l),
        }
    }
    1
}

/// # Safety
/// As for [`configure`].
unsafe extern "C-unwind" fn configure_to_resolve(configuration: *mut luarequire_Configuration) {
    // SAFETY: as above, and `configure` has filled it in.
    unsafe {
        configure(configuration);
        (*configuration).reset = Some(reset);
        (*configuration).get_loadname = Some(get_cache_key);
        (*configuration).get_cache_key = Some(get_cache_key);
        (*configuration).load = Some(load);
    }
}

unsafe extern "C-unwind" fn reset(
    _: *mut lua_State,
    context: *mut c_void,
    script: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe { start(context, script, Navigator::start_to_resolve) }
}

unsafe extern "C-unwind" fn get_cache_key(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    let key = |navigator: &Navigator| Some([CACHE_PREFIX, &navigator.resolved_path()?].concat());
    // SAFETY: called by Luau's library.
    unsafe { write_name(context, key, buffer, buffer_size, size) }
}

/// Leaves the path on top of `l`, where the module would be.
unsafe extern "C-unwind" fn load(
    l: *mut lua_State,
    context: *mut c_void,
    _required: *const c_char,
    _chunk_name: *const c_char,
    _load_name: *const c_char,
) -> c_int {
    // SAFETY: called by Luau's library, in a call with room for this value. The library found the module just
    // before.
    unsafe {
        let path = with_navigator(context, |navigator| navigator.resolved_path());
        let path = path.unwrap_or_default();
        lua_pushlstring(l, path.as_ptr().cast(), path.len());
    }
    1
}
