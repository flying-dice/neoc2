//! The functions of Luau's `coroutine` that have to know of tasks.

use std::{
    ffi::{CStr, c_int},
    ptr,
};

use luau_sys::*;

use super::{has_ended, is_script, is_waiting, record_failure, set_waiting, unschedule};
use crate::state::raise;

/// Puts these in the place of Luau's own.
///
/// # Safety
/// As for [`install`](super::install).
pub(super) unsafe fn replace(l: *mut lua_State) {
    // SAFETY: as above. There is room for the few values pushed here.
    unsafe {
        lua_getfield(l, LUA_GLOBALSINDEX, c"coroutine".as_ptr());
        for (name, call, continuation) in [
            (
                c"close",
                close as lua_CFunction,
                Some(finish_close as lua_Continuation),
            ),
            (c"resume", resume, Some(finish_resume)),
            (c"wrap", wrap, None),
        ] {
            lua_getfield(l, -1, name.as_ptr());
            lua_pushcclosurek(l, Some(call), name.as_ptr(), 1, continuation);
            lua_setfield(l, -2, name.as_ptr());
        }
        lua_settop(l, -2);
    }
}

/// Luau's own `coroutine.close`, which is the first upvalue, but it also takes the coroutine out of the schedule.
unsafe extern "C-unwind" fn close(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let coroutine = lua_tothread(l, 1);
        // Luau refuses any other one.
        let can_close = !coroutine.is_null()
            && (lua_costatus(l, coroutine) == LUA_COSUS || has_ended(l, coroutine));
        if can_close {
            unschedule(l, coroutine);
            set_waiting(coroutine, false);
        }
        call_in_place(l, FIRST_UPVALUE)
    }
}

/// Luau's own `coroutine.resume`, which is the first upvalue, but for coroutines that wait.
unsafe extern "C-unwind" fn resume(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let coroutine = lua_tothread(l, 1);
        if !coroutine.is_null() && is_waiting(coroutine) {
            lua_pushboolean(l, 0);
            lua_pushstring(l, CANNOT_RESUME_WAITING.as_ptr());
            return 2;
        }
        if !coroutine.is_null() && has_ended(l, coroutine) {
            return call_in_place(l, FIRST_UPVALUE);
        }
        let count = call_in_place(l, FIRST_UPVALUE);
        end_script_if_failed(l, count)
    }
}

unsafe extern "C-unwind" fn finish_resume(l: *mut lua_State, status: c_int) -> c_int {
    // SAFETY: called by Luau, for the function that `resume` has called.
    unsafe {
        let count = continue_in_place(l, FIRST_UPVALUE, status);
        end_script_if_failed(l, count)
    }
}

/// An error of the script ends it, also if a task has resumed it and got the error, or that of a part that it left for its end. Returns the count,
/// which is that of the results of Luau's `coroutine.resume`.
///
/// # Safety
/// Only for what that returns to one of the two above, for a coroutine that had not ended before.
unsafe fn end_script_if_failed(l: *mut lua_State, count: c_int) -> c_int {
    // SAFETY: as above, so the coroutine is the first value. If it has failed, `false` and the error are on top. If what it left for its end
    // waits, the count is negative, and Luau comes back later.
    unsafe {
        if count == 2 && lua_toboolean(l, -2) == 0 && is_script(l, lua_tothread(l, 1)) {
            record_failure(l, true);
        }
    }
    count
}

unsafe extern "C-unwind" fn finish_close(l: *mut lua_State, status: c_int) -> c_int {
    // SAFETY: called by Luau, for the function that `close` has called.
    unsafe { continue_in_place(l, FIRST_UPVALUE, status) }
}

/// Luau's own `coroutine.wrap`, which is the first upvalue, but for coroutines that wait.
unsafe extern "C-unwind" fn wrap(l: *mut lua_State) -> c_int {
    /// Behind the coroutine, which is all that Luau's function has.
    const LUAU_FUNCTION: c_int = FIRST_UPVALUE - 1;

    unsafe extern "C-unwind" fn resume_wrapped(l: *mut lua_State) -> c_int {
        // SAFETY: called by Luau, with these upvalues.
        unsafe {
            if is_waiting(lua_tothread(l, FIRST_UPVALUE)) {
                raise(l, &CANNOT_RESUME_WAITING.to_string_lossy());
            }
            call_in_place(l, LUAU_FUNCTION)
        }
    }
    unsafe extern "C-unwind" fn finish_wrapped(l: *mut lua_State, status: c_int) -> c_int {
        // SAFETY: as above.
        unsafe { continue_in_place(l, LUAU_FUNCTION, status) }
    }

    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        call_in_place(l, FIRST_UPVALUE);
        if lua_getupvalue(l, -1, 1).is_null() || lua_tothread(l, -1).is_null() {
            raise(l, "this version of Luau has another `coroutine.wrap`");
        }
        lua_insert(l, -2);
        lua_pushcclosurek(
            l,
            Some(resume_wrapped),
            ptr::null(),
            2,
            Some(finish_wrapped),
        );
    }
    1
}

/// Runs a C function of Luau's library as if Luau had called that and not the one that is running. So its errors name the right line, it
/// costs next to nothing, and no script can get at it with `debug.info`.
///
/// # Safety
/// `l` must be running a call of a function with this upvalue, which must be a C function. It gets the same upvalues. If it can
/// yield, the running one needs a continuation with [`continue_in_place`].
unsafe fn call_in_place(l: *mut lua_State, upvalue: c_int) -> c_int {
    // SAFETY: as above.
    unsafe { lua_tocfunction(l, upvalue).map_or(0, |function| function(l)) }
}

/// # Safety
/// Only in the continuation of a function that called [`call_in_place`] with this upvalue.
unsafe fn continue_in_place(l: *mut lua_State, upvalue: c_int, status: c_int) -> c_int {
    // SAFETY: as above.
    unsafe { continuation_at(l, upvalue).map_or(0, |go_on| go_on(l, status)) }
}

/// Luau has no such status. The words are those that it has for the others.
const CANNOT_RESUME_WAITING: &CStr = c"cannot resume waiting coroutine";
