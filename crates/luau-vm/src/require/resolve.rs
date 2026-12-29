//! Lute's `resolveModule`: finds the file of a module and does not load it. It goes by Lute's rules, which are not those
//! of `require` here, see `module_path.rs`. And the same for Lute's `typeofModule`, which finds and reads what a module requires.

use std::{
    borrow::Cow,
    ffi::{CStr, c_char, c_int, c_void},
    path::Path,
};

use luau_sys::*;

use super::{
    Navigator, allow_or_raise, configuration, configure, count_alias, find_configuration,
    go_to_named_script, module_path::ModulePath, path_of, with_navigator, write_name,
};
use crate::{
    limits::{limiter_of, seconds_left},
    state::raise,
    tags::light::NAVIGATOR_KEY,
};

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
        let navigator = kept_navigator(l);
        let has_bare_packages =
            with_navigator(navigator, |navigator| navigator.has_bare_packages());
        lute_resolve_module(l, configure_to_resolve, navigator, has_bare_packages)
    }
}

/// For scripts to call with the path of a file. Returns the types of what that module returns.
pub(crate) unsafe fn type_of_module(l: *mut lua_State, memory: lute_NativeMemory) -> c_int {
    // SAFETY: as above.
    unsafe {
        let navigator = kept_navigator(l);
        let files = lute_ModuleFiles {
            init: configure_to_find_types,
            context: navigator,
            push_found,
            push_file,
            is_file,
            push_input,
            prepare_configuration,
            has_bare_packages: with_navigator(navigator, |navigator| navigator.has_bare_packages()),
        };
        lute_type_of_module(l, files, memory, seconds_left(l))
    }
}

/// # Safety
/// `l` must be running a call.
unsafe fn kept_navigator(l: *mut lua_State) -> *mut c_void {
    // SAFETY: as above, so there is room for one value.
    unsafe {
        lua_rawgetptagged(l, LUA_REGISTRYINDEX, key(), NAVIGATOR_KEY);
        let navigator = lua_touserdata(l, -1);
        if navigator.is_null() {
            raise(l, "there is no `require` here");
        }
        lua_settop(l, -2);
        let deadline = limiter_of(l).deadline();
        with_navigator(navigator, |navigator| navigator.set_deadline(deadline));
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
        (*configuration).to_alias_override = Some(only_count_alias);
        (*configuration).jump_to_alias = Some(jump_to_alias);
        (*configuration).to_parent = Some(to_parent);
        (*configuration).to_child = Some(to_child);
        (*configuration).get_chunkname = Some(get_path);
        (*configuration).get_config_status = Some(get_config_status);
        (*configuration).get_luau_config_timeout = Some(prepare_configuration);
    }
}

/// # Safety
/// As for [`configure`].
unsafe extern "C-unwind" fn configure_to_find_types(configuration: *mut luarequire_Configuration) {
    // SAFETY: as above, and `configure_to_resolve` has filled it in.
    unsafe {
        configure_to_resolve(configuration);
        (*configuration).reset = Some(reset_to_find_types);
        (*configuration).to_alias_override = Some(to_library_alias);
    }
}

unsafe extern "C-unwind" fn reset_to_find_types(
    _: *mut lua_State,
    context: *mut c_void,
    script: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe { go_to_named_script(context, script, Navigator::start_to_find_types) }
}

unsafe extern "C-unwind" fn to_library_alias(
    l: *mut lua_State,
    context: *mut c_void,
    name: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        count_alias(l, context, MAX_ALIASES);
        let Ok(name) = CStr::from_ptr(name).to_str() else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| navigator.go_to_alias_with_types(name))
    }
}

unsafe extern "C-unwind" fn push_found(l: *mut lua_State, context: *mut c_void) {
    // SAFETY: called by the type checker, in a call of a script.
    unsafe {
        let source = with_navigator(context, |navigator| navigator.resolved_source());
        push_or_nil(l, source.as_deref());
    }
}

unsafe extern "C-unwind" fn push_file(
    l: *mut lua_State,
    context: *mut c_void,
    path: *const c_char,
) {
    // SAFETY: called by the type checker, in a call of a script.
    unsafe {
        let path = path_of(CStr::from_ptr(path));
        let read =
            |path: Cow<Path>| with_navigator(context, |navigator| navigator.read_as_written(&path));
        push_or_nil(l, path.and_then(read).as_deref());
    }
}

unsafe extern "C-unwind" fn push_input(l: *mut lua_State, context: *mut c_void) {
    // SAFETY: called by the type checker, in a call of a script.
    unsafe {
        let module = with_navigator(context, |navigator| navigator.module_for_input());
        let input = module.and_then(|module| {
            let permissions = with_navigator(context, |navigator| navigator.permissions());
            allow_or_raise(l, &*permissions, module, None);
            with_navigator(context, |navigator| navigator.input())
        });
        push_or_nil(l, input.as_deref());
    }
}

/// `l` is the VM of the configuration, which ends no later than the script.
unsafe extern "C-unwind" fn prepare_configuration(
    l: *mut lua_State,
    context: *mut c_void,
) -> c_int {
    // SAFETY: called by Luau's library or by the type checker, right before the configuration runs.
    unsafe {
        let most = configuration::limit_and_prepare(l);
        let left = with_navigator(context, |navigator| navigator.time_left());
        left.map_or(most, |left| {
            most.min(left.as_millis().try_into().unwrap_or(most))
        })
    }
}

/// Until the VM has the text, it is in the memory of the host, as what every Rust function returns. That does not count for the
/// limit of a script: reading a file in a script does the same.
///
/// # Safety
/// `l` must be running a call, with room for one value.
unsafe fn push_or_nil(l: *mut lua_State, text: Option<&[u8]>) {
    // SAFETY: as above.
    unsafe {
        match text {
            Some(text) => lua_pushlstring(l, text.as_ptr().cast(), text.len()),
            None => lua_pushnil(l),
        }
    }
}

unsafe extern "C-unwind" fn is_file(context: *mut c_void, path: *const c_char) -> bool {
    // SAFETY: called by the type checker.
    unsafe {
        let path = path_of(CStr::from_ptr(path));
        path.is_some_and(|path| {
            with_navigator(context, |navigator| navigator.is_file_as_written(&path))
        })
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
    l: *mut lua_State,
    context: *mut c_void,
) -> ConfigStatus {
    // SAFETY: called by Luau's library.
    unsafe { find_configuration(l, context, Navigator::read_configuration_to_resolve) }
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
