//! What Luau's library leaves out when it runs a `.config.luau`.

use std::ffi::c_int;

use luau_sys::*;

use crate::{state::abort_on_panic, vm::load_source};

/// The most milliseconds that a configuration can run, before its result is read. It is what the library has as its default.
const TIMEOUT: c_int = 2000;

/// The most bytes that the VM of a configuration can take, because the limits of the calling VM do not count in it.
const MAX_MEMORY: usize = 64 << 20;

/// As [`prepare`], and holds the VM to [`MAX_MEMORY`]. Returns the most milliseconds that the configuration can run.
///
/// # Safety
/// As for [`prepare`], and `luaL_newstate` must have made the VM.
pub(super) unsafe extern "C-unwind" fn limit_and_prepare(l: *mut lua_State) -> c_int {
    // SAFETY: as above.
    abort_on_panic(|| unsafe {
        limit_vm_memory(l, MAX_MEMORY);
        prepare(l);
    });
    TIMEOUT
}

/// Prepares the VM that the library has made for a configuration. Without enough memory it leaves a text to
/// run, which is an error for the script.
///
/// # Safety
/// `l` must be that VM, before it runs, and there must be a protected call around it, also in another VM.
pub(super) unsafe fn prepare(l: *mut lua_State) {
    // SAFETY: as above. The VM is new, so it has room.
    unsafe {
        let has_configuration = lua_gettop(l) == 1 && lua_type(l, 1) == LUA_TFUNCTION;
        // Only another version of Luau can do this, and then no test with a configuration passes.
        assert!(has_configuration, "Luau has no configuration to run yet");
        (*lua_callbacks(l)).userthread = Some(share_timer);
        if load_source(l, c"=configuration", include_bytes!("configuration.luau")) {
            lua_pushvalue(l, 1);
            // If this fails, its error is what is left to run, and that is an error too.
            lua_pcall(l, 1, 1, 0);
        }
        lua_remove(l, 1);
    }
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
