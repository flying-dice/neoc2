//! What coroutines wait for: calls of async Rust functions, with what these keep, and how a coroutine gets what it has waited for.

use std::{
    ffi::c_int,
    mem,
    ptr::{self, NonNull},
    time::Instant,
};

use luau_sys::*;

use super::{add_turn, check_not_stopped, reserve, with_tasks, within_limits};
use crate::{
    place::running_c_function,
    schedule::{Call, Coroutine, EndedWait, Finish, ResumeWith, Schedule, Turn, WaitResult},
    state::finish_call,
    typed::drop_quietly,
    vm::{Error, protect},
};

/// A text of Luau that an async call borrows: an argument of the call, or in a table that is one. [`wait_for_call`] keeps it. Copies would be memory that Luau does not know of, which a script could fill with many
/// calls that wait.
pub struct KeptText<T: ?Sized>(NonNull<T>);

impl<T: ?Sized> KeptText<T> {
    /// # Safety
    /// The text must be an argument of the running call of Luau, or an item of a table that is an argument and that no script can reach, such as the copy
    /// that `State::replace_table_by_copy` leaves. What this returns may only be in the future that this call gives to [`wait_for_call`].
    pub(crate) unsafe fn new(text: &T) -> Self {
        Self(text.into())
    }

    pub fn get(&self) -> &T {
        // SAFETY: as for `new`. Luau never moves or changes a text, and keeps it while something refers to it.
        unsafe { self.0.as_ref() }
    }
}

/// Starts to wait for an async Rust function. The C function that calls this must return the result at once, and needs no continuation, because the coroutine is resumed with the results.
/// Its arguments are kept until the call has finished, also if something else resumes or closes the coroutine before.
///
/// # Safety
/// `l` must be running a call of a function that keeps its name or something else in its first upvalue.
pub(crate) unsafe fn wait_for_call(l: *mut lua_State, call: Call) -> c_int {
    // SAFETY: as above. Luau gives each call room for a few values.
    unsafe {
        reserve(l, Schedule::reserve_call);
        let reference = reference_with_arguments(l);
        lua_settop(l, 0);
        with_tasks(l, |tasks| tasks.schedule.add_after(call, l, reference));
        // If this raises an error, the call goes on without anybody in it, as in Lute.
        lua_yield(l, 0)
    }
}

/// The places in the table of [`reference_with_arguments`]. The arguments follow.
const COROUTINE_IN_TABLE: c_int = 1;
/// The name of an async function, for [`State::function_name`](crate::State::function_name). For a function of another VM it is that VM, which must stay until the call is answered.
const FIRST_UPVALUE_IN_TABLE: c_int = 2;

/// A reference to a table with the running coroutine, the first upvalue of the running function, and the arguments of its call.
///
/// # Safety
/// `l` must be running a call of a function with an upvalue.
unsafe fn reference_with_arguments(l: *mut lua_State) -> c_int {
    // SAFETY: as above.
    unsafe {
        let arguments = lua_gettop(l);
        // `lua_checkstack` would refuse it to a call with nearly as many arguments as a script can give.
        lua_rawcheckstack(l, 3);
        lua_createtable(l, arguments + FIRST_UPVALUE_IN_TABLE, 0);
        lua_insert(l, 1);
        for place in (1..=arguments).rev() {
            lua_rawseti(l, 1, FIRST_UPVALUE_IN_TABLE + place);
        }
        lua_pushvalue(l, FIRST_UPVALUE);
        lua_rawseti(l, 1, FIRST_UPVALUE_IN_TABLE);
        lua_pushthread(l);
        lua_rawseti(l, 1, COROUTINE_IN_TABLE);
        lua_ref(l, 1)
    }
}

/// Leaves what a coroutine has waited for on its stack, and gives it a turn. As in Lute, one that was closed meanwhile only gets a turn for an error, but the values are there all the same.
/// Fails if there is no memory for them, or if a limit has stopped the script.
///
/// # Safety
/// As for [`run`](super::run).
pub(super) unsafe fn give_turn(main: *mut lua_State, waited: EndedWait) -> Result<(), Error> {
    let EndedWait {
        coroutine,
        reference,
        result,
    } = waited;
    // SAFETY: as for `run`. The reference keeps the coroutine alive.
    unsafe {
        let was_closed = lua_isthreadreset(coroutine) != 0;
        if was_closed {
            // Not later: with what it gets below, it looks as if it could go on.
            let closed = with_tasks(main, |tasks| {
                tasks.limiter.requests.take_closed_root(coroutine)
            });
            if let Some(reference) = closed {
                lua_unref(main, reference);
            }
        }
        let (given, reference) = match result {
            WaitResult::Values(count) => (Ok(ResumeWith::Values(count)), reference),
            WaitResult::SecondsSince(start) => (give_seconds(main, coroutine, start), reference),
            WaitResult::ResultOf(finish) => give_results(main, coroutine, reference, finish),
        };
        let kept = with_tasks(main, |tasks| tasks.kept.take());
        match given {
            Err(error) => {
                lua_unref(main, reference);
                Err(error)
            }
            Ok(ResumeWith::Values(_)) if was_closed => {
                lua_unref(main, reference);
                Ok(())
            }
            Ok(resume_with) => {
                let turn = Turn {
                    coroutine,
                    reference,
                    resume_with,
                    kept,
                };
                add_turn(main, turn)
            }
        }
    }
}

/// How long it has waited, in whole milliseconds as in Lute. A script can have filled this stack with as many values as it may have. Lute then writes this behind it. Here it gets room for this all the same.
///
/// # Safety
/// As for [`run`](super::run). The coroutine must be alive.
unsafe fn give_seconds(
    main: *mut lua_State,
    coroutine: Coroutine,
    start: Instant,
) -> Result<ResumeWith, Error> {
    // SAFETY: as above.
    let now = unsafe { with_tasks(main, |tasks| tasks.schedule.now()) };
    let seconds = (now - start).as_millis() as f64 / 1000.0;
    // SAFETY: as above. Making room can fail for lack of memory.
    unsafe {
        within_limits(main, coroutine, || {
            protect(main, |l| {
                make_room_on_other(l, coroutine, 1);
                lua_pushnumber(coroutine, seconds);
            })
        })?;
    }
    Ok(ResumeWith::Values(1))
}

/// Gives what an async call has returned, or its error. The reference is that of [`reference_with_arguments`]. Also returns the one that the caller must release: to the coroutine alone, so that nothing keeps the arguments, or still the given one if this failed before.
///
/// # Safety
/// As for [`run`](super::run). The coroutine must be the one of the reference.
unsafe fn give_results(
    main: *mut lua_State,
    coroutine: Coroutine,
    mut reference: c_int,
    finish: Finish,
) -> (Result<ResumeWith, Error>, c_int) {
    let mut finish = Some(finish);
    let mut given = ResumeWith::Values(0);
    // SAFETY: as above. In the protected call, only the table is on the stack at first.
    let result = unsafe {
        let give = |l| {
            lua_rawgeti(l, LUA_REGISTRYINDEX, reference);
            lua_rawgeti(l, 1, COROUTINE_IN_TABLE);
            // From now on, nothing keeps the arguments of the call but this stack.
            let arguments_reference = mem::replace(&mut reference, lua_ref(l, -1));
            lua_unref(l, arguments_reference);
            lua_rawgeti(l, 1, FIRST_UPVALUE_IN_TABLE);
            lua_insert(l, -2);
            lua_pushcclosurek(l, Some(results_of_call), ptr::null(), 2, None);
            lua_pushlightuserdatatagged(l, (&raw mut finish).cast(), 0);
            let status = lua_pcall(l, 1, LUA_MULTRET, 0);
            let count = lua_gettop(l) - 1;
            make_room_on_other(l, coroutine, count);
            lua_xmove(l, coroutine, count);
            given = match status {
                LUA_OK => ResumeWith::Values(count),
                _ => ResumeWith::Error,
            };
        };
        within_limits(main, coroutine, || protect(main, give))
    };
    drop_quietly(finish);
    // SAFETY: as above.
    let result = result.and_then(|()| unsafe { check_not_stopped(main) });
    (result.map(|()| given), reference)
}

/// The upvalues of [`results_of_call`]. The first is what [`FIRST_UPVALUE_IN_TABLE`] says, and the other is the coroutine that waits.
const WAITING_COROUTINE: c_int = FIRST_UPVALUE - 1;

/// Returns what the [`Finish`] gives that its argument points to, or raises its error. This is not in the coroutine that called the async function, because that can be anywhere by now.
unsafe extern "C-unwind" fn results_of_call(l: *mut lua_State) -> c_int {
    // SAFETY: only `give_results` calls this, with an `Option<Finish>` that outlives the call. A script never runs above this, so none can find it.
    unsafe {
        let finish = (*lua_touserdata(l, 1).cast::<Option<Finish>>()).take();
        lua_settop(l, 0);
        finish.map_or(0, |finish| finish_call(l, finish))
    }
}

/// The coroutine that gets what the running call returns or raises, if that is [`results_of_call`].
///
/// # Safety
/// `l` must be running a call, with room for one value.
pub(crate) unsafe fn coroutine_of_results(l: *mut lua_State) -> Option<Coroutine> {
    // SAFETY: as above.
    unsafe {
        let is_it = running_c_function(l)
            .is_some_and(|function| ptr::fn_addr_eq(function, results_of_call as lua_CFunction));
        is_it.then(|| lua_tothread(l, WAITING_COROUTINE))
    }
}
