//! What Luau's library leaves out when it runs a `.config.luau`.

use std::ffi::c_int;

use luau_sys::*;

use crate::vm::load_source;

/// The most milliseconds that a configuration can take. It is what the library has as its default.
const TIMEOUT: c_int = 2000;

/// Prepares the VM that the library has made for a configuration. Returns [`TIMEOUT`].
///
/// # Safety
/// `l` must be that VM, before it runs, with the configuration as the function on top.
pub(super) unsafe fn prepare(l: *mut lua_State) -> c_int {
    // SAFETY: as above. The VM is new, so it has room. Only a lack of memory makes one of these fail, and
    // ends the process, as in the library itself.
    unsafe {
        (*lua_callbacks(l)).userthread = Some(share_timer);
        let is_loaded = load_source(l, c"=configuration", include_bytes!("configuration.luau"));
        lua_pushvalue(l, -2);
        let is_wrapped = is_loaded && lua_pcall(l, 1, 1, 0) == LUA_OK;
        assert!(is_wrapped, "not enough memory for a configuration");
        lua_remove(l, -2);
    }
    TIMEOUT
}

/// The library looks for its timer in the thread that runs, but only gives it to the first one. So without
/// this, a coroutine in a configuration ends the process.
///
/// # Safety
/// Only for Luau, which calls it for each thread that it makes or, without a parent, ends.
unsafe extern "C-unwind" fn share_timer(parent: *mut lua_State, thread: *mut lua_State) {
    if !parent.is_null() {
        // SAFETY: as above.
        unsafe { lua_setthreaddata(thread, lua_getthreaddata(parent)) };
    }
}
