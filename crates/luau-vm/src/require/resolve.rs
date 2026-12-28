//! Lute's `resolveModule`: finds the file of a module and does not load it. It goes by Lute's rules, which are not those
//! of `require` here, see `module_path.rs`.

use std::ffi::{CStr, c_char, c_int, c_void};

use luau_sys::*;

use super::{
    Navigator, configure, count_alias, go_to_named_script, module_path::ModulePath, path_of,
    with_navigator, write_name,
};
use crate::{state::raise, tags::light::NAVIGATOR_KEY};

/// The place in the registry of the navigator of `require`. Its address is the key, which no script has.
static NAVIGATOR: u8 = 0;

fn key() -> *mut c_void {
    (&raw const NAVIGATOR).cast_mut().cast()
}

/// # Safety
/// As for [`push_require`](super::push_require).
pub(crate) unsafe fn keep_navigator(l: *mut lua_State, navigator: *mut Navigator) {
    // SAFETY: as above.
    unsafe {
        lua_pushlightuserdatatagged(l, navigator.cast(), NAVIGATOR_KEY);
        lua_rawsetptagged(l, LUA_REGISTRYINDEX, key(), NAVIGATOR_KEY);
    }
}

/// For scripts to call, with what is given to `require`, and with the name of the script that does so, such as
/// `@/shop/main.luau`. Returns the path of the file or folder.
pub(crate) unsafe extern "C-unwind" fn resolve_module(l: *mut lua_State) -> c_int {
    // SAFETY: called by a script, so there is room for the few values pushed here. The navigator lives as long as the VM.
    unsafe {
        lua_rawgetptagged(l, LUA_REGISTRYINDEX, key(), NAVIGATOR_KEY);
        let navigator = lua_touserdata(l, -1);
        if navigator.is_null() {
            raise(l, "there is no `require` here");
        }
        lua_settop(l, -2);
        lute_resolve_module(l, configure_to_resolve, navigator)
    }
}

/// # Safety
/// As for [`configure`].
unsafe extern "C-unwind" fn configure_to_resolve(configuration: *mut luarequire_Configuration) {
    // SAFETY: as above, and `configure` has filled it in.
    unsafe {
        configure(configuration);
        (*configuration).reset = Some(reset);
        (*configuration).to_alias_override = Some(only_count_alias);
        (*configuration).jump_to_alias = Some(jump_to_alias);
        (*configuration).to_parent = Some(to_parent);
        (*configuration).to_child = Some(to_child);
        (*configuration).get_chunkname = Some(get_path);
        (*configuration).get_config_status = Some(get_config_status);
    }
}

unsafe extern "C-unwind" fn reset(
    _: *mut lua_State,
    context: *mut c_void,
    script: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe { go_to_named_script(context, script, Navigator::start_to_resolve) }
}

/// Each one takes some of the stack of the thread. Lute has no limit, and crashes when that is full, after more than 10,000. Here it must not get full,
/// also in a thread with a small one.
const MAX_ALIASES: usize = 1000;

/// Only aliases in configurations are found, as in Lute, so not `@std`.
unsafe extern "C-unwind" fn only_count_alias(
    l: *mut lua_State,
    context: *mut c_void,
    _: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe { count_alias(l, context, MAX_ALIASES) };
    NAVIGATE_NOT_FOUND
}

unsafe extern "C-unwind" fn to_parent(_: *mut lua_State, context: *mut c_void) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        with_navigator(context, |navigator| {
            navigator.while_resolving(ModulePath::go_to_parent)
        })
    }
}

unsafe extern "C-unwind" fn to_child(
    _: *mut lua_State,
    context: *mut c_void,
    name: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let name = CStr::from_ptr(name).to_bytes();
        with_navigator(context, |navigator| {
            navigator.while_resolving(|module, files| module.go_to_child(files, name))
        })
    }
}

unsafe extern "C-unwind" fn jump_to_alias(
    _: *mut lua_State,
    context: *mut c_void,
    path: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Some(path) = path_of(CStr::from_ptr(path)) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| {
            navigator.go_to_configured_to_resolve(&path)
        })
    }
}

unsafe extern "C-unwind" fn get_config_status(
    _: *mut lua_State,
    context: *mut c_void,
) -> ConfigStatus {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, Navigator::read_configuration_to_resolve) }
}

unsafe extern "C-unwind" fn get_path(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe { write_name(context, Navigator::resolved_file, buffer, buffer_size, size) }
}
