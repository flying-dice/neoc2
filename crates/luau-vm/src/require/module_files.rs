//! How the type checker reads modules, and the configurations around them.

use std::{
    ffi::{CStr, c_int, c_void},
    path::Path,
    ptr,
};

use luau_sys::*;

use super::{
    Navigator, configuration,
    navigator::{PathTooLong, path_of},
    resolve::{NO_REQUIRE, resolve_module},
    with_navigator,
};
use crate::state::raise;

/// Where the VM keeps the pointer to the navigator, for [`MODULE_FILES`]. Scripts cannot get at it.
const NAVIGATOR: &CStr = c"luau-vm.navigator";

/// # Safety
/// `l` must have room for one value, and `navigator` must live as long as the VM.
pub(super) unsafe fn keep_navigator(l: *mut lua_State, navigator: *mut Navigator) {
    // SAFETY: as above.
    unsafe {
        lua_pushlightuserdatatagged(l, navigator.cast(), 0);
        lua_setfield(l, LUA_REGISTRYINDEX, NAVIGATOR.as_ptr());
    }
}

/// How the type checker gets at the files of modules.
pub(crate) const MODULE_FILES: lute_ModuleFiles = lute_ModuleFiles {
    read: read_file,
    resolve: resolve_file,
    configurations: read_configurations,
    prepare_configuration,
};

/// Until the VM has the text, it is in the memory of the host, as what every Rust function returns. That does not count for the
/// limit of a script: `fs.read` in a script does the same.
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
        if with_kept_navigator(l, |navigator| navigator.is_at_rust_module()) {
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
        let files = match around {
            Some(Ok(files)) => files,
            Some(Err(PathTooLong)) => raise(
                l,
                "the path of the module is too long to look for configurations",
            ),
            None => Vec::new(),
        };
        lua_createtable(l, 0, 0);
        let mut place = 0;
        for file in files {
            // One at a time, as only what the VM has counts for its memory limit.
            let contents =
                with_kept_navigator(l, |navigator| navigator.read_located(&file.real_path));
            let Some(contents) = contents else {
                continue;
            };
            lua_pushlstring(l, contents.as_ptr().cast(), contents.len());
            lua_rawseti(l, -2, place + 1);
            lua_pushboolean(l, file.is_luau.into());
            lua_rawseti(l, -2, place + 2);
            place += 2;
        }
    }
    1
}

/// `l` is the VM of a configuration in Luau, right before it runs. Returns the most milliseconds that it can run.
unsafe extern "C-unwind" fn prepare_configuration(l: *mut lua_State) -> c_int {
    // SAFETY: as above. The script that has asked for a type runs in a protected call.
    unsafe { configuration::limit_and_prepare(l) }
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
        with_kept_navigator(l, |navigator| ask(navigator, &path_of(path)?))
    }
}

/// # Safety
/// `l` must be running a call, and `ask` must not call Luau.
unsafe fn with_kept_navigator<R>(l: *mut lua_State, ask: impl FnOnce(&Navigator) -> R) -> R {
    // SAFETY: as above. The navigator lives as long as the VM.
    unsafe { with_navigator(kept_navigator(l), |navigator| ask(navigator)) }
}

/// # Safety
/// `l` must be running a call.
unsafe fn kept_navigator(l: *mut lua_State) -> *mut c_void {
    // SAFETY: as above, so there is room for one value.
    unsafe {
        lua_getfield(l, LUA_REGISTRYINDEX, NAVIGATOR.as_ptr());
        let navigator = lua_touserdata(l, -1);
        // This takes away only the pointer. The VM owns the navigator.
        lua_settop(l, -2);
        if navigator.is_null() {
            raise(l, NO_REQUIRE);
        }
        navigator
    }
}
