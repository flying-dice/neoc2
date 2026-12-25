//! Tasks: Luau coroutines that wait without holding each other up. [`run`] runs a script with all of its tasks. The only loop is in
//! [`run_turns`], which resumes them one after the other.
//!
//! An error may only be raised on the state that is running a call. So whatever can raise one, such as making a table,
//! happens there, and values are then moved to the coroutine, which never raises.

use std::{
    cell::RefCell,
    ffi::{CStr, c_int},
    io::{self, Write},
    mem,
    ptr::{self, NonNull},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    limits::Limiter,
    schedule::{Anchor, Call, Coroutine, Finish, Schedule, Turn},
    state::{NativeFunction, abort_on_panic, finish_call, raise, text_at},
    vm::{Error, Offer, protect},
    worker::{NewVm, Role, Serving, Workers},
};

pub(crate) struct Tasks {
    pub limiter: Rc<Limiter>,
    pub schedule: Schedule,
    /// What the coroutine that is about to go on was waiting for.
    finish: Option<Finish>,
    /// The main coroutine of the script that runs, or the one that runs what that has left for its end.
    script: Coroutine,
    /// Keeps the latter alive.
    script_reference: Option<c_int>,
    /// A reference to the error that the main coroutine did not catch. It ends the script.
    failure: Option<c_int>,
    /// Whether another coroutine did not catch one. The script goes on, but has failed when it ends. Its workers share this.
    pub has_failed_task: Arc<AtomicBool>,
    /// Tells of such an error, when it happens.
    pub report: Rc<dyn Fn(&str)>,
    /// References to texts that no call needs any more. A call can end while Luau or the schedule is in use, so it only leaves them here.
    released_texts: Rc<RefCell<Vec<c_int>>>,
    /// Scripts have numbers for times, counted from here.
    start: Instant,
    /// Makes the VM of each worker, if there can be any.
    pub new_vm: Option<NewVm>,
    /// Those that the script has started.
    pub workers: Workers,
    pub role: Role,
    /// If the script is a worker itself.
    pub serving: Option<Rc<Serving>>,
}

impl Tasks {
    pub fn new(limiter: Rc<Limiter>) -> Self {
        Self {
            limiter,
            schedule: Schedule::default(),
            finish: None,
            script: ptr::null_mut(),
            script_reference: None,
            failure: None,
            has_failed_task: Arc::default(),
            // If nobody can read it, the result of the script still says that there was one.
            report: Rc::new(|error| drop(writeln!(io::stderr(), "{error}"))),
            released_texts: Rc::default(),
            start: Instant::now(),
            new_vm: None,
            workers: Workers::default(),
            role: Role::default(),
            serving: None,
        }
    }
}

/// A text of Luau that an async call borrows. Copies would be memory that Luau does not know of, which a script could fill with many
/// calls that wait.
pub struct KeptText<T: ?Sized> {
    text: NonNull<T>,
    reference: c_int,
    released: Rc<RefCell<Vec<c_int>>>,
}

impl<T: ?Sized> KeptText<T> {
    pub fn get(&self) -> &T {
        // SAFETY: `keep_text` made this. Luau never moves or changes a text, and keeps it while there is a reference to it.
        unsafe { self.text.as_ref() }
    }
}

impl<T: ?Sized> Drop for KeptText<T> {
    fn drop(&mut self) {
        self.released.borrow_mut().push(self.reference);
    }
}

/// # Safety
/// `l` must be running a call, and the text must be that of this argument. What this returns must be gone before the VM is.
pub(crate) unsafe fn keep_text<T: ?Sized>(
    l: *mut lua_State,
    text: NonNull<T>,
    argument: c_int,
) -> KeptText<T> {
    // SAFETY: as above.
    unsafe {
        release_texts(l);
        let reference = lua_ref(l, argument);
        KeptText {
            text,
            reference,
            released: with_tasks(l, |tasks| tasks.released_texts.clone()),
        }
    }
}

/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks.
unsafe fn release_texts(l: *mut lua_State) {
    // SAFETY: as above, and nothing uses these references any more.
    unsafe {
        for reference in with_tasks(l, |tasks| tasks.released_texts.take()) {
            lua_unref(l, reference);
        }
    }
}

/// The functions of Lute's `task`, except that times are only numbers of seconds. For a [`Module`](crate::Module).
///
/// - `spawn(f, ...)` runs a function or coroutine at once, until it waits. `resume` does so with a coroutine only.
/// - `defer(f, ...)` runs it after everything whose turn it is already, and `delay(seconds, f, ...)` after a time. All of
///   these return the coroutine.
/// - `wait(seconds?)` lets others run for that time, and returns how long it took. `deferSelf()` lets those run whose turn it is
///   already.
///
/// Nothing else can resume a coroutine that waits, in one of these two or for an async call: `coroutine.resume` returns an error, and the others
/// raise it. One that has called `coroutine.yield` waits for just that.
///
/// A coroutine has one turn or time at most. `spawn` and `resume` use it up, and `defer` and `delay` refuse a coroutine that has one.
/// `coroutine.resume` leaves one from `defer` or `delay` as it is, so the coroutine is resumed again then, unless it waits by then.
///
/// `coroutine.close` cancels one, and drops what it waits for.
///
/// An error that nothing in a task catches ends that task, and the others go on: see [`Vm::run`](crate::Vm::run).
pub fn task_functions() -> Vec<Offer> {
    let function = |call| NativeFunction { call, resume: None };
    // SAFETY: any script may call these.
    unsafe {
        vec![
            Offer::without_integers(c"spawn", function(spawn)),
            Offer::without_integers(c"defer", function(defer)),
            Offer::without_integers(c"resume", function(resume)),
            Offer::without_integers(
                c"deferSelf",
                NativeFunction {
                    call: defer_self,
                    resume: Some(finish_defer_self),
                },
            ),
            Offer::without_integers(c"delay", function(delay)),
            Offer::without_integers(
                c"wait",
                NativeFunction {
                    call: wait,
                    resume: Some(finish_wait),
                },
            ),
        ]
    }
}

/// # Safety
/// `l` must be running a protected call in a VM where nothing has run, and `tasks` must live as long as the VM. From now on, only
/// `with_tasks` may use it while a script runs, and only `Vm::tasks` while the VM is idle.
pub(crate) unsafe fn install(l: *mut lua_State, tasks: *mut Tasks) {
    // SAFETY: as above. There is room for the few values pushed here.
    unsafe {
        (*lua_callbacks(l)).userdata = tasks.cast();
        lua_getfield(l, LUA_GLOBALSINDEX, c"coroutine".as_ptr());
        lua_getfield(l, -1, c"close".as_ptr());
        lua_pushcclosurek(l, Some(close), c"close".as_ptr(), 1, Some(finish_close));
        lua_setfield(l, -2, c"close".as_ptr());
        lua_getfield(l, -1, c"resume".as_ptr());
        lua_pushcclosurek(
            l,
            Some(coroutine_resume),
            c"resume".as_ptr(),
            1,
            Some(finish_coroutine_resume),
        );
        lua_setfield(l, -2, c"resume".as_ptr());
        lua_getfield(l, -1, c"wrap".as_ptr());
        lua_pushcclosurek(l, Some(coroutine_wrap), c"wrap".as_ptr(), 1, None);
        lua_setfield(l, -2, c"wrap".as_ptr());
        lua_settop(l, -2);
    }
}

/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks. `ask` must not call what can raise an error or run a script, which could come
/// back here. It may ask for the status of a coroutine.
pub(crate) unsafe fn with_tasks<R>(l: *mut lua_State, ask: impl FnOnce(&mut Tasks) -> R) -> R {
    // SAFETY: as above, so nothing else is using the tasks.
    abort_on_panic(|| ask(unsafe { &mut *(*lua_callbacks(l)).userdata.cast::<Tasks>() }))
}

/// Runs a script and everything that it starts. When this returns, no coroutine or call of it is left. Work that a call has given to
/// another thread can go on there.
///
/// # Safety
/// `main` must be the idle main state of a VM with [`install`]ed tasks. The script must be a new state of it with a function
/// on top, and must stay alive.
pub(crate) unsafe fn run(main: *mut lua_State, script: Coroutine) -> Result<(), Error> {
    // SAFETY: as above. `protect` gets an idle state each time, and room for a few values.
    unsafe {
        let result = protect(main, |l| {
            lua_pushthread(script);
            lua_xmove(script, l, 1);
            let anchor = anchor_with_arguments(l);
            with_tasks(l, |tasks| {
                tasks.schedule.add(script, anchor);
                tasks.script = script;
                if tasks.serving.is_none() {
                    tasks.has_failed_task.store(false, Ordering::Relaxed);
                }
            });
        })
        .and_then(|()| run_turns(main));
        let result = result.and_then(|()| {
            let script = with_tasks(main, |tasks| tasks.script);
            if lua_costatus(main, script) == LUA_COSUS {
                return Err("the script waits for something that never happens".into());
            }
            Ok(())
        });
        // They have nobody left to work for.
        let result = result.and(with_tasks(main, |tasks| mem::take(&mut tasks.workers)).end());
        let result = result.and_then(|()| {
            let has_failed = with_tasks(main, |tasks| {
                // A worker leaves it to the script to tell.
                tasks.serving.is_none() && tasks.has_failed_task.load(Ordering::Relaxed)
            });
            if has_failed {
                return Err("a task of the script failed".into());
            }
            Ok(())
        });
        // The callers of a worker look for this, once Luau has collected the calls that have no answer yet.
        let result = with_tasks(main, |tasks| {
            if tasks.limiter.is_too_late() {
                tasks.limiter.end_script();
            }
            tasks.limiter.explain(result)
        });
        if let Err(error) = &result
            && let Some(serving) = with_tasks(main, |tasks| tasks.serving.clone())
        {
            serving.fail(error);
        }
        let (failure, script_reference, anchors) = with_tasks(main, |tasks| {
            tasks.finish = None;
            tasks.script = ptr::null_mut();
            (
                tasks.failure.take(),
                tasks.script_reference.take(),
                tasks.schedule.end(),
            )
        });
        for anchor in anchors {
            release(main, anchor);
        }
        release_texts(main);
        if let Some(script) = script_reference {
            lua_unref(main, script);
        }
        // The text of an error can come from a function of the script, which can start others that fail.
        if let Some(failure) = failure {
            lua_unref(main, failure);
        }
        result
    }
}

/// # Safety
/// As for [`run`].
unsafe fn run_turns(main: *mut lua_State) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        loop {
            // The script need not stay for one that something else resumed until its end.
            while let Some(coroutine) = with_tasks(main, |tasks| tasks.schedule.next_timer())
                && lua_costatus(main, coroutine) != LUA_COSUS
            {
                unschedule(main, coroutine);
            }
            if with_tasks(main, |tasks| tasks.schedule.is_empty()) {
                return Ok(());
            }
            let is_too_late = with_tasks(main, |tasks| {
                let end = tasks.limiter.deadline();
                tasks.schedule.wait_for_turns(end)?;
                // What has its turn is stopped in it, so that the error names its line.
                Ok(tasks.limiter.is_too_late() && tasks.schedule.end_of_round().is_none())
            })
            .map_err(|error| cannot_wait(&error))?;
            if is_too_late {
                return Err("the time was up while the script waited".into());
            }
            if let Some(failure) = with_tasks(main, |tasks| tasks.schedule.take_watch_failure()) {
                return Err(failure);
            }
            release_texts(main);
            let end = with_tasks(main, |tasks| tasks.schedule.end_of_round());
            while let Some(turn) = with_tasks(main, |tasks| tasks.schedule.next(end)) {
                let mut turn = Some(turn);
                let result = protect(main, |l| {
                    if let Some(turn) = turn.take() {
                        take_turn(l, turn);
                    }
                });
                if let Some(turn) = turn {
                    // There was no memory for the protected call.
                    release(main, turn.anchor);
                }
                result?;
                if let Some(failure) = with_tasks(main, |tasks| tasks.failure.take()) {
                    let result = protect_on_new_state(main, |l| {
                        lua_rawgeti(l, LUA_REGISTRYINDEX, failure);
                        luaL_tolstring(l, -1, ptr::null_mut());
                        lua_error(l)
                    });
                    lua_unref(main, failure);
                    return result;
                }
                // Such as while the text of an error was made. The limiter tells the reason.
                if with_tasks(main, |tasks| tasks.limiter.was_stopped()) {
                    return Err("the script was stopped".into());
                }
            }
        }
    }
}

/// Runs what a script can have a part in, such as its `__tostring`. It could replace the globals of the state that this
/// runs on, so that is a new one.
///
/// # Safety
/// `main` must be the idle main state.
unsafe fn protect_on_new_state(
    main: *mut lua_State,
    mut body: impl FnMut(*mut lua_State),
) -> Result<(), Error> {
    let mut result = Ok(());
    // SAFETY: as above. The stack of `l` keeps the new state alive, which is idle.
    unsafe { protect(main, |l| result = protect(lua_newthread(l), &mut body))? };
    result
}

pub(crate) fn cannot_wait(error: &std::io::Error) -> Error {
    format!("cannot wait for anything: {error}")
}

/// # Safety
/// `l` must be the main state, running a protected call.
unsafe fn take_turn(l: *mut lua_State, turn: Turn) {
    let Turn {
        coroutine,
        anchor,
        finish,
    } = turn;
    // SAFETY: as above. The coroutine is alive because of its anchor, and then because of what is on the stack.
    unsafe {
        let count = anchor.arguments;
        lua_rawgeti(l, LUA_REGISTRYINDEX, anchor.reference);
        // First, because the rest can raise an error.
        release(l, anchor);
        if count > 0 {
            luaL_checkstack(l, count + 1, c"arguments".as_ptr());
            for place in 1..=count + 1 {
                lua_rawgeti(l, 1, place);
            }
            lua_remove(l, 1);
        }
        // It may have ended before its turn, if something else resumed it.
        if lua_costatus(l, coroutine) != LUA_COSUS {
            return;
        }
        move_arguments(l, coroutine, count);
        lua_settop(l, 1);
        with_tasks(l, |tasks| tasks.finish = finish);
        set_waiting(coroutine, false);
        resume_with_finalizers(l, coroutine, count);
    }
}

/// Resumes a coroutine until it waits or ends, and then runs what it left for its end.
///
/// # Safety
/// `l` must be running a protected call, with the coroutine on top of its stack. That must be suspended and have as many
/// arguments on its own.
unsafe fn resume_with_finalizers(
    l: *mut lua_State,
    mut coroutine: Coroutine,
    mut arguments: c_int,
) {
    // SAFETY: as above, and as there is no more than one value on `l` for each round, it has room.
    unsafe {
        let is_script = with_tasks(l, |tasks| tasks.script == coroutine);
        loop {
            let limiter = with_tasks(l, |tasks| tasks.limiter.clone());
            let before = limiter.enter(coroutine);
            let status = lua_resume(coroutine, l, arguments);
            limiter.leave(before);
            if status == LUA_YIELD || status == LUA_BREAK {
                if status == LUA_YIELD {
                    // Nobody wants what it yields. What a function left there while it waits is below that.
                    lua_settop(coroutine, 0);
                }
                return;
            }
            // Not so if it could not be resumed at all, such as with too many inside each other.
            let has_failed = lua_costatus(l, coroutine) == LUA_COERR;
            if lua_hasfinalizers(coroutine) != 0 && (status == LUA_OK || has_failed) {
                (coroutine, arguments) = make_finalizer(l, coroutine, has_failed, is_script);
                if is_script {
                    keep_as_script(l, coroutine);
                }
                lua_replace(l, -2);
                continue;
            }
            if status == LUA_OK {
                // With its results on the stack, it would count as suspended.
                lua_settop(coroutine, 0);
            } else {
                lua_xmove(coroutine, l, 1);
                end_with_failure(l, is_script);
                lua_settop(l, -2);
            }
            return;
        }
    }
}

/// Leaves a coroutine on top of the stack that runs what this one has left for its end, which may wait. If it failed, its error is told
/// already here, because that may never finish. Returns how many arguments the new one has.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values. The coroutine must have ended, with finalizers.
unsafe fn make_finalizer(
    l: *mut lua_State,
    coroutine: Coroutine,
    has_failed: bool,
    is_script: bool,
) -> (Coroutine, c_int) {
    /// Takes the error that is known, and a function that raises it at its end.
    unsafe extern "C-unwind" fn run_after_error(l: *mut lua_State) -> c_int {
        // SAFETY: called by Luau, with these two.
        unsafe { lua_pcallyieldable(l, 0, 0, 0) }
    }
    /// Luau's equality is not enough: NaN is not equal to itself, and neither is a vector with one.
    unsafe fn is_same(l: *mut lua_State, one: c_int, other: c_int) -> bool {
        // SAFETY: only for `finish_after_error`, with indices of its stack.
        unsafe {
            if lua_type(l, one) != lua_type(l, other) {
                return false;
            }
            let number = |index| luaL_checknumber(l, index).to_bits();
            let vector = |index| *lua_tovector(l, index).cast::<[u32; 3]>();
            match lua_type(l, one) {
                LUA_TNUMBER => number(one) == number(other),
                LUA_TVECTOR => vector(one) == vector(other),
                _ => lua_rawequal(l, one, other) != 0,
            }
        }
    }
    unsafe extern "C-unwind" fn finish_after_error(l: *mut lua_State, status: c_int) -> c_int {
        // SAFETY: called by Luau, with the known error at the bottom, and any new one on top.
        unsafe {
            if status != LUA_OK && !is_same(l, 1, -1) {
                lua_error(l);
            }
        }
        0
    }

    // SAFETY: as above.
    unsafe {
        let finalizer = lua_newthread(l);
        if has_failed {
            lua_pushcclosurek(
                l,
                Some(run_after_error),
                c"finalize".as_ptr(),
                0,
                Some(finish_after_error),
            );
            lua_xmove(coroutine, l, 1);
            end_with_failure(l, is_script);
            // Its finalizers get the error too.
            lua_pushvalue(l, -1);
            lua_xmove(l, coroutine, 1);
        }
        lua_pushfinalizerfunction(l, coroutine, 0);
        let arguments = if has_failed { 2 } else { 0 };
        lua_xmove(l, finalizer, arguments + 1);
        (finalizer, arguments)
    }
}

/// What the script has left for its end is a part of it.
///
/// # Safety
/// `l` must be running a protected call, with this coroutine on top of its stack.
unsafe fn keep_as_script(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        let reference = lua_ref(l, -1);
        let before = with_tasks(l, |tasks| {
            tasks.script = coroutine;
            tasks.script_reference.replace(reference)
        });
        if let Some(before) = before {
            lua_unref(l, before);
        }
    }
}

/// For the error on top of the stack, which a coroutine did not catch: that of the script ends it, and any other is reported.
///
/// # Safety
/// `l` must be running a protected call, with room for three more values.
unsafe fn end_with_failure(l: *mut lua_State, is_script: bool) {
    // SAFETY: as above.
    unsafe {
        // What stops all, a limit or the end of the script of a worker, can come up in any coroutine.
        let is_stopped = with_tasks(l, |tasks| {
            tasks.limiter.was_stopped() || tasks.role.is_stopped()
        });
        if is_script || is_stopped {
            if with_tasks(l, |tasks| tasks.failure.is_none()) {
                let error = lua_ref(l, -1);
                with_tasks(l, |tasks| tasks.failure = Some(error));
            }
        } else {
            let report = with_tasks(l, |tasks| {
                tasks.has_failed_task.store(true, Ordering::Relaxed);
                tasks.report.clone()
            });
            let text = text_of_error(l);
            abort_on_panic(|| report(&text));
        }
    }
}

/// How the error on top of the stack shows itself. A script can have a part in that, which then runs with globals of its own.
///
/// # Safety
/// `l` must be running a protected call, with room for three more values.
pub(crate) unsafe fn text_of_error(l: *mut lua_State) -> String {
    unsafe extern "C-unwind" fn show(l: *mut lua_State) -> c_int {
        // SAFETY: called by Luau, with the error.
        unsafe { luaL_tolstring(l, 1, ptr::null_mut()) };
        1
    }
    // SAFETY: as above. The stack keeps the new state alive, which has room for a few values.
    unsafe {
        let shows = lua_newthread(l);
        lua_pushcclosurek(l, Some(show), c"show".as_ptr(), 0, None);
        lua_pushvalue(l, -3);
        lua_xmove(l, shows, 2);
        // Unlike a protected call, this counts on from `l`: what shows an error can fail with an error that shows itself, and so on. It
        // cannot wait, because `luaL_tolstring` calls the script. If it fails, there is the error of that instead, which need not be a text.
        lua_resume(shows, l, 1);
        let text = if lua_type(shows, -1) == LUA_TSTRING {
            text_at(shows, -1)
        } else {
            "an error that cannot be shown".into()
        };
        // It has ended, whatever the script has planned for it.
        lua_settop(shows, 0);
        unschedule(l, shows);
        lua_settop(l, -2);
        text
    }
}

/// Moves the topmost values of `l` to a coroutine that is about to get them.
///
/// # Safety
/// `l` must be running a call with so many values, and the coroutine must be alive and not running.
unsafe fn move_arguments(l: *mut lua_State, coroutine: Coroutine, count: c_int) {
    // SAFETY: as above.
    unsafe {
        if lua_checkstack(coroutine, count) == 0 {
            raise(l, "too many arguments to resume");
        }
        lua_xmove(l, coroutine, count);
    }
}

/// Starts to wait for an async Rust function. The C function that calls this must return the result at once, and must have
/// [`finish_wait_for_call`] as its continuation.
///
/// # Safety
/// `l` must be running a call.
pub(crate) unsafe fn wait_for_call(l: *mut lua_State, call: Call) -> c_int {
    // SAFETY: as above. Luau gives each call room for a few values.
    unsafe {
        let anchor = prepare_to_wait(l);
        with_tasks(l, |tasks| tasks.schedule.add_after(call, l, anchor));
        lua_yield(l, 0)
    }
}

/// # Safety
/// Only for Luau, when the coroutine that called [`wait_for_call`] is resumed.
pub(crate) unsafe extern "C-unwind" fn finish_wait_for_call(
    l: *mut lua_State,
    status: c_int,
) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        lua_settop(l, 0);
        finish_with_arguments(l, status)
    }
}

/// As [`finish_wait_for_call`], but the arguments of the call are still on the stack.
///
/// # Safety
/// As there.
pub(crate) unsafe extern "C-unwind" fn finish_with_arguments(l: *mut lua_State, _: c_int) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        match with_tasks(l, |tasks| tasks.finish.take()) {
            Some(finish) => finish_call(l, finish),
            None => raise(l, "resumed without a result, which is a bug in neoc"),
        }
    }
}

pub(crate) unsafe extern "C-unwind" fn spawn(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let coroutine = coroutine_to_schedule(
            l,
            1,
            "task.spawn: Expected a thread or function as the first argument.",
        );
        resume_with_arguments(l, coroutine)
    }
}

unsafe extern "C-unwind" fn resume(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        if lua_type(l, 1) != LUA_TTHREAD {
            raise(l, "Expected a thread as the first argument.");
        }
        resume_with_arguments(l, lua_tothread(l, 1))
    }
}

/// # Safety
/// `l` must be running a call, with the coroutine as its first value.
unsafe fn resume_with_arguments(l: *mut lua_State, coroutine: Coroutine) -> c_int {
    // SAFETY: as above.
    unsafe {
        let status = match lua_costatus(l, coroutine) {
            LUA_COSUS if is_waiting(coroutine) => Some("waiting"),
            LUA_COSUS => None,
            LUA_CORUN => Some("running"),
            LUA_CONOR => Some("normal"),
            _ => Some("dead"),
        };
        if let Some(status) = status {
            raise(l, &format!("cannot resume thread with status {status}"));
        }
        let arguments = lua_gettop(l) - 1;
        move_arguments(l, coroutine, arguments);
        unschedule(l, coroutine);
        lua_pushvalue(l, 1);
        resume_with_finalizers(l, coroutine, arguments);
        lua_settop(l, 1);
    }
    1
}

unsafe extern "C-unwind" fn defer(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let (coroutine, anchor) = prepare_to_schedule(
            l,
            1,
            "task.defer: Expected a thread or function as the first argument.",
        );
        with_tasks(l, |tasks| tasks.schedule.add(coroutine, anchor));
    }
    1
}

unsafe extern "C-unwind" fn defer_self(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        if lua_gettop(l) != 0 {
            raise(l, "task.deferSelf does not take any arguments");
        }
        let anchor = prepare_to_wait(l);
        with_tasks(l, |tasks| tasks.schedule.add(l, anchor));
        lua_yield(l, 0)
    }
}

unsafe extern "C-unwind" fn finish_defer_self(_: *mut lua_State, _: c_int) -> c_int {
    0
}

unsafe extern "C-unwind" fn delay(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        if lua_type(l, 1) != LUA_TNUMBER {
            let name = CStr::from_ptr(luaL_typename(l, 1)).to_string_lossy();
            raise(l, &format!("invalid type {name} passed into task.delay"));
        }
        let duration = duration(luaL_checknumber(l, 1));
        // Lute's words, which name the wrong function.
        let (coroutine, anchor) =
            prepare_to_schedule(l, 2, "can only pass threads or functions to task.spawn");
        let time = Instant::now() + duration;
        with_tasks(l, |tasks| tasks.schedule.add_at(time, coroutine, anchor));
    }
    1
}

unsafe extern "C-unwind" fn wait(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        // As in Lute, anything else is no time.
        let duration = duration(if lua_type(l, 1) == LUA_TNUMBER {
            luaL_checknumber(l, 1)
        } else {
            0.0
        });
        let anchor = prepare_to_wait(l);
        let now = Instant::now();
        let start = with_tasks(l, |tasks| {
            tasks.schedule.add_at(now + duration, l, anchor);
            now - tasks.start
        });
        lua_settop(l, 0);
        lua_pushnumber(l, start.as_secs_f64());
        lua_yield(l, 0)
    }
}

unsafe extern "C-unwind" fn finish_wait(l: *mut lua_State, _: c_int) -> c_int {
    // SAFETY: called by Luau. `wait` left the time at which it started.
    unsafe {
        let start = luaL_checknumber(l, 1);
        let now = with_tasks(l, |tasks| tasks.start.elapsed()).as_secs_f64();
        lua_settop(l, 0);
        lua_pushnumber(l, now - start);
    }
    1
}

/// Luau's own `coroutine.close`, which is the first upvalue, but it also takes the coroutine out of the schedule.
unsafe extern "C-unwind" fn close(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        // Luau would raise these without the line in the script, because this function calls it.
        let coroutine = lua_tothread(l, 1);
        if coroutine.is_null() {
            luaL_typeerrorL(l, 1, c"thread".as_ptr());
        }
        if ![LUA_COSUS, LUA_COFIN, LUA_COERR].contains(&lua_costatus(l, coroutine)) {
            let status = if coroutine == l { "running" } else { "normal" };
            raise(l, &format!("cannot close {status} coroutine"));
        }
        unschedule(l, coroutine);
        set_waiting(coroutine, false);
        luaL_checkstack(l, 1, c"arguments".as_ptr());
        lua_pushvalue(l, FIRST_UPVALUE);
        lua_insert(l, 1);
        lua_callyieldable(l, lua_gettop(l) - 1, LUA_MULTRET)
    }
}

/// Luau's own `coroutine.resume`, which is the first upvalue, but for coroutines that wait.
unsafe extern "C-unwind" fn coroutine_resume(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let coroutine = lua_tothread(l, 1);
        if !coroutine.is_null() && is_waiting(coroutine) {
            lua_pushboolean(l, 0);
            lua_pushstring(l, RESUMES_WAITING.as_ptr());
            return 2;
        }
        call_in_place(l, FIRST_UPVALUE)
    }
}

unsafe extern "C-unwind" fn finish_coroutine_resume(l: *mut lua_State, status: c_int) -> c_int {
    // SAFETY: called by Luau, for the function that `coroutine_resume` has called.
    unsafe { continue_in_place(l, FIRST_UPVALUE, status) }
}

/// Luau's own `coroutine.wrap`, which is the first upvalue, but for coroutines that wait.
unsafe extern "C-unwind" fn coroutine_wrap(l: *mut lua_State) -> c_int {
    /// Behind the coroutine, which is all that Luau's function has.
    const LUAU_FUNCTION: c_int = FIRST_UPVALUE - 1;

    unsafe extern "C-unwind" fn resume_wrapped(l: *mut lua_State) -> c_int {
        // SAFETY: called by Luau, with these upvalues.
        unsafe {
            if is_waiting(lua_tothread(l, FIRST_UPVALUE)) {
                raise(l, &RESUMES_WAITING.to_string_lossy());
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

/// Runs a C function of Luau's library as if Luau had called that and not the one that is running. So its errors name the right line, and it
/// costs next to nothing.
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

/// What Luau says of a coroutine with another status.
const RESUMES_WAITING: &CStr = c"cannot resume waiting coroutine";

/// Whether only the loop may resume this coroutine. Asked at each resumption, so it is with the coroutine and not in the schedule.
///
/// # Safety
/// The coroutine must be alive.
unsafe fn is_waiting(coroutine: Coroutine) -> bool {
    // SAFETY: as above.
    unsafe { !lua_getthreaddata(coroutine).is_null() }
}

/// # Safety
/// The coroutine must be alive.
unsafe fn set_waiting(coroutine: Coroutine, is_waiting: bool) {
    let mark = if is_waiting {
        coroutine.cast()
    } else {
        ptr::null_mut()
    };
    // SAFETY: as above. Nothing else uses this, and nobody follows the pointer.
    unsafe { lua_setthreaddata(coroutine, mark) };
}

unsafe extern "C-unwind" fn finish_close(l: *mut lua_State, _: c_int) -> c_int {
    // SAFETY: called by Luau, with only the results on the stack.
    unsafe { lua_gettop(l) }
}

/// 30 years is as good as for ever, and still a time that every system has.
fn duration(seconds: f64) -> Duration {
    const LONGEST: f64 = 1e9;
    // NaN is not more than 0 either.
    if seconds > 0.0 {
        Duration::from_secs_f64(seconds.min(LONGEST))
    } else {
        Duration::ZERO
    }
}

/// Replaces a function as this argument by a new coroutine for it. Raises `expected` if it is something else.
///
/// # Safety
/// `l` must be running a call.
unsafe fn coroutine_to_schedule(l: *mut lua_State, argument: c_int, expected: &str) -> Coroutine {
    // SAFETY: as above.
    unsafe {
        match lua_type(l, argument) {
            LUA_TTHREAD => {}
            LUA_TFUNCTION => {
                luaL_checkstack(l, 2, c"arguments".as_ptr());
                let coroutine = lua_newthread(l);
                lua_pushvalue(l, argument);
                lua_xmove(l, coroutine, 1);
                lua_replace(l, argument);
            }
            _ => raise(l, expected),
        }
        lua_tothread(l, argument)
    }
}

/// Anchors the function or coroutine that is this argument, with those behind it as its own. Leaves only the coroutine.
/// Refuses one that cannot be scheduled.
///
/// # Safety
/// `l` must be running a call.
unsafe fn prepare_to_schedule(
    l: *mut lua_State,
    argument: c_int,
    expected: &str,
) -> (Coroutine, Anchor) {
    // SAFETY: as above.
    unsafe {
        let coroutine = coroutine_to_schedule(l, argument, expected);
        for _ in 1..argument {
            lua_remove(l, 1);
        }
        check_can_schedule(l, coroutine);
        release_ended(l);
        (coroutine, anchor_with_arguments(l))
    }
}

/// Lets go of coroutines that something else has finished before their turn. Without this, a script could fill the memory with them.
///
/// # Safety
/// `l` must be running a call.
unsafe fn release_ended(l: *mut lua_State) {
    // SAFETY: as above. The anchors come from the schedule, so nothing uses them again.
    unsafe {
        let ended = with_tasks(l, |tasks| {
            tasks.schedule.sweep(|coroutine| has_ended(l, coroutine))
        });
        for anchor in ended {
            release(l, anchor);
        }
    }
}

/// # Safety
/// Both must be alive, and of the same VM.
unsafe fn has_ended(l: *mut lua_State, coroutine: Coroutine) -> bool {
    // SAFETY: as above.
    [LUA_COFIN, LUA_COERR].contains(&unsafe { lua_costatus(l, coroutine) })
}

/// Refuses one that is scheduled, because two reasons to resume it would each take the other's turn, and one that has ended.
///
/// # Safety
/// `l` must be running a call, and the coroutine must be alive.
unsafe fn check_can_schedule(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        // One can wait and not be scheduled: that of a module, which cannot wait, and stays where it is.
        if is_waiting(coroutine) || with_tasks(l, |tasks| tasks.schedule.contains(coroutine)) {
            raise(l, "this coroutine is already waiting or deferred");
        }
        if has_ended(l, coroutine) {
            raise(l, "cannot resume dead coroutine");
        }
    }
}

/// Anchors the running coroutine. It gives up any other turn that it had, because one that was
/// deferred, and then resumed by something else, could not wait otherwise.
///
/// # Safety
/// `l` must be running a call.
unsafe fn prepare_to_wait(l: *mut lua_State) -> Anchor {
    // SAFETY: as above.
    unsafe {
        check_can_wait(l);
        unschedule(l, l);
        luaL_checkstack(l, 1, c"coroutine".as_ptr());
        lua_pushthread(l);
        let reference = lua_ref(l, -1);
        lua_settop(l, -2);
        set_waiting(l, true);
        Anchor {
            reference,
            arguments: 0,
        }
    }
}

/// # Safety
/// `l` must be running a call.
pub(crate) unsafe fn check_can_wait(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        if lua_isyieldable(l) == 0 {
            raise(
                l,
                "cannot wait here: a metamethod, or a function that Luau's library calls, must return at once",
            );
        }
    }
}

/// Raises nothing.
///
/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks, and be running a call or be the idle main state.
pub(crate) unsafe fn unschedule(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        if let Some(anchor) = with_tasks(l, |tasks| tasks.schedule.remove(coroutine)) {
            release(l, anchor);
        }
    }
}

/// Anchors the coroutine that is the first value on the stack, with those above it as its arguments. Leaves only the coroutine.
///
/// # Safety
/// `l` must be running a call.
unsafe fn anchor_with_arguments(l: *mut lua_State) -> Anchor {
    // SAFETY: as above.
    unsafe {
        let arguments = lua_gettop(l) - 1;
        if arguments > 0 {
            luaL_checkstack(l, 1, c"arguments".as_ptr());
            lua_createtable(l, arguments + 1, 0);
            lua_insert(l, 1);
            for place in (1..=arguments + 1).rev() {
                lua_rawseti(l, 1, place);
            }
        }
        let reference = lua_ref(l, 1);
        if arguments > 0 {
            lua_rawgeti(l, 1, 1);
            lua_remove(l, 1);
        }
        Anchor {
            reference,
            arguments,
        }
    }
}

/// # Safety
/// `l` must belong to the VM of the anchor, which must not be used again.
unsafe fn release(l: *mut lua_State, anchor: Anchor) {
    // SAFETY: as above. This never raises an error.
    unsafe { lua_unref(l, anchor.reference) };
}

#[cfg(test)]
mod tests;
