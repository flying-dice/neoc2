//! Finds the file that a `require` in some script would load, and does not load it. The type checker also reads such files
//! and the configurations around them here.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    path::Path,
    ptr,
};

use luau_sys::*;

use super::{Navigator, configure, path_of, start, with_navigator, write_name};
use crate::state::{bytes_at, raise};

/// Where the VM keeps Luau's function for this. Scripts cannot get at it.
const RESOLVE: &CStr = c"luau-vm.resolve";

/// Where the VM keeps the pointer to the navigator, for [`MODULE_FILES`]. Scripts cannot get at it.
const NAVIGATOR: &CStr = c"luau-vm.navigator";

/// Luau's library keeps resolved paths where it keeps loaded modules. This keeps their keys apart from those of modules, which
/// start with a `@` or a `=`.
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

/// How the type checker gets at the files of modules.
pub(crate) const MODULE_FILES: lute_ModuleFiles = lute_ModuleFiles {
    read: read_file,
    resolve: resolve_file,
    configurations: read_configurations,
};

unsafe extern "C-unwind" fn read_file(l: *mut lua_State) -> c_int {
    // SAFETY: called with the path of a file.
    unsafe {
        match ask_about_path(l, |navigator, path| navigator.read(path)) {
            Some(contents) => lua_pushlstring(l, contents.as_ptr().cast(), contents.len()),
            None => lua_pushnil(l),
        }
    }
    1
}

/// As [`resolve_module`], but nil for a Rust module. Its name could also be the path of a file.
unsafe extern "C-unwind" fn resolve_file(l: *mut lua_State) -> c_int {
    // SAFETY: called as `resolve_module`, which has checked that there is a navigator, and has just used it.
    unsafe {
        resolve_module(l);
        if with_navigator(navigator(l), |navigator| navigator.is_at_rust_module()) {
            lua_pushnil(l);
        }
    }
    1
}

unsafe extern "C-unwind" fn read_configurations(l: *mut lua_State) -> c_int {
    // SAFETY: called with the path of a module. There is room for the few values pushed here.
    unsafe {
        let around = ask_about_path(l, |navigator, path| {
            Some(navigator.configurations_around(path))
        });
        // There are none around what cannot be a path.
        let Some(files) = around.unwrap_or(Some(Vec::new())) else {
            raise(l, "the path of the module has too many folders");
        };
        lua_createtable(l, 0, 0);
        let mut place = 0;
        for (path, is_luau) in files {
            // One at a time, as only what the VM has counts for its memory limit.
            let Some(contents) = with_navigator(navigator(l), |navigator| navigator.read(&path))
            else {
                continue;
            };
            lua_pushlstring(l, contents.as_ptr().cast(), contents.len());
            lua_rawseti(l, -2, place + 1);
            lua_pushboolean(l, is_luau.into());
            lua_rawseti(l, -2, place + 2);
            place += 2;
        }
    }
    1
}

/// Asks the navigator about the path that is the first argument.
///
/// # Safety
/// `l` must be running a call.
unsafe fn ask_about_path<R>(
    l: *mut lua_State,
    ask: impl FnOnce(&Navigator, &Path) -> Option<R>,
) -> Option<R> {
    // SAFETY: as above.
    unsafe {
        let path = CStr::from_ptr(luaL_checklstring(l, 1, ptr::null_mut()));
        with_navigator(navigator(l), |navigator| ask(navigator, &path_of(path)?))
    }
}

/// # Safety
/// `l` must be running a call. The navigator lives as long as the VM, and nothing may call Luau while it is in use.
unsafe fn navigator(l: *mut lua_State) -> *mut c_void {
    // SAFETY: as above, so there is room for one value.
    unsafe {
        lua_getfield(l, LUA_REGISTRYINDEX, NAVIGATOR.as_ptr());
        let navigator = lua_touserdata(l, -1);
        // This takes away only the pointer. The VM owns the navigator.
        lua_settop(l, -2);
        if navigator.is_null() {
            raise(l, "there is no `require` here");
        }
        navigator
    }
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
