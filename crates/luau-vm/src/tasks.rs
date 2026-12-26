//! Tasks: Luau coroutines that wait without holding each other up. [`run`] runs a script with all of its tasks. The only loop is in
//! [`run_turns`], which resumes them one after the other.
//!
//! An error may only be raised on the state that is running a call. So whatever can raise one, such as making a table,
//! happens there, and values are then moved to the coroutine, which never raises.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    ptr::{self, NonNull},
    rc::Rc,
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    child::{Children, NewVm, Parent},
    limits::Limiter,
    place::stack_lines,
    schedule::{Anchor, Call, Coroutine, Finish, Schedule, Turn},
    state::{NativeFunction, abort_on_panic, finish_call, raise, text_at},
    time::seconds_of_duration,
    vm::{Error, Offer, protect},
};

mod coroutine;

pub(crate) struct Tasks {
    pub limiter: Rc<Limiter>,
    schedule: Schedule,
    /// What the coroutine that is about to go on was waiting for.
    finish: Option<Finish>,
    /// The main part of the script, until it has ended. It is a task as any other, but for its error: see `script_error`.
    script: Option<Script>,
    /// What the script did not catch, if nothing was left to do then. So it is the result. Otherwise it is reported as that of a task.
    script_error: Option<String>,
    /// Whether an error was reported. The others go on, but the script has failed when it ends.
    has_failed_task: bool,
    /// Whether the last script that ran failed only because of errors that were reported. A script can have an error of its own with the text of [`TASK_FAILED`].
    pub has_only_reported_errors: bool,
    /// Tells of that error, when it happens.
    pub report: Rc<dyn Fn(&str)>,
    /// Whether the text of an error has the lines of the stack.
    pub shows_stack: bool,
    /// Scripts have numbers for times, counted from here.
    start: Instant,
    /// Makes the VMs of `vm.create`, if scripts can have some.
    pub new_child: Option<NewVm>,
    /// Those of the script that runs, and released ones that may not have ended yet.
    pub children: Children,
    /// Where the calls come from if this is such a VM itself.
    pub parent: Option<Rc<Parent>>,
}

#[derive(Clone, Copy)]
struct Script {
    coroutine: Coroutine,
    /// Keeps it alive.
    reference: c_int,
}

impl Tasks {
    pub fn new(limiter: Rc<Limiter>) -> Self {
        Self {
            limiter,
            schedule: Schedule::default(),
            finish: None,
            script: None,
            script_error: None,
            has_failed_task: false,
            has_only_reported_errors: false,
            // If nobody can read it, the result of the script still says that there was one.
            report: Rc::new(|error| drop(writeln!(io::stderr(), "{error}"))),
            shows_stack: false,
            start: Instant::now(),
            new_child: None,
            children: Children::default(),
            parent: None,
        }
    }
}

/// A text of Luau that an async call borrows: an argument of the call. It stays on the stack of the coroutine that waits. So nothing else keeps
/// it, or has to let go of it. Copies would be memory that Luau does not know of, which a script could fill with many calls that wait.
pub struct KeptText<T: ?Sized>(NonNull<T>);

impl<T: ?Sized> KeptText<T> {
    /// # Safety
    /// The text must be an argument of the running call of Luau. What this returns must be gone when that call is, so it may only be in the
    /// future of [`wait_for_call`].
    pub(crate) unsafe fn new(text: &T) -> Self {
        Self(text.into())
    }

    pub fn get(&self) -> &T {
        // SAFETY: as for `new`. Luau never moves or changes a text, and keeps it while it is on a stack.
        unsafe { self.0.as_ref() }
    }
}

/// The functions of Lute's `task`. For a [`Module`](crate::Module).
///
/// A time is a number of seconds, or a duration of [`time_functions`](crate::time_functions).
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
/// A coroutine that has not ended has one turn or time at most. `spawn` and `resume` use it up, and `defer` and `delay` refuse a coroutine that has one.
/// `coroutine.resume` leaves one from `defer` or `delay` as it is, so the coroutine is resumed again then, unless it has ended or waits by then.
/// One that has ended can get any number of them. Each is an error when it comes, except without arguments for one that has returned or was closed.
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
/// `l` must be running a protected call in a VM where nothing has run, and `tasks` must live as long as the VM. From now on,
/// only `with_tasks` may use it while a script runs, and only `Vm` while it is idle.
pub(crate) unsafe fn install(l: *mut lua_State, tasks: *mut Tasks) {
    // SAFETY: as above. There is room for the few values pushed here.
    unsafe {
        (*lua_callbacks(l)).userdata = tasks.cast();
        coroutine::replace(l);
    }
}

/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks. `ask` must not call what can raise an error or run a script, which could come
/// back here. It may ask for the status of a coroutine.
pub(crate) unsafe fn with_tasks<R>(l: *mut lua_State, ask: impl FnOnce(&mut Tasks) -> R) -> R {
    // SAFETY: as above, so nothing else is using the tasks.
    abort_on_panic(|| ask(unsafe { &mut *(*lua_callbacks(l)).userdata.cast::<Tasks>() }))
}

/// The error of a script in which something failed that was [reported](crate::Vm::report_failed_tasks) already.
pub const TASK_FAILED: &str = "a task of the script failed";

/// Runs a script and everything that it starts. When this returns, no coroutine or call of it is left. Work that a call has given to
/// another thread can go on there.
///
/// # Safety
/// `main` must be the idle main state of a VM with [`install`]ed tasks. The script must be a new state of it with a function
/// on top, and the reference one to it, which this releases.
pub(crate) unsafe fn run(
    main: *mut lua_State,
    coroutine: Coroutine,
    reference: c_int,
) -> Result<(), Error> {
    // SAFETY: as above. `protect` gets an idle state each time, and room for a few values.
    unsafe {
        with_tasks(main, |tasks| {
            tasks.script = Some(Script {
                coroutine,
                reference,
            });
            tasks.has_failed_task = false;
            tasks.has_only_reported_errors = false;
        });
        let result = protect(main, |l| {
            lua_pushthread(coroutine);
            lua_xmove(coroutine, l, 1);
            let anchor = anchor_with_arguments(l, 1);
            with_tasks(l, |tasks| tasks.schedule.add(coroutine, anchor));
        })
        .and_then(|()| run_turns(main));
        let result = result.and_then(|()| {
            let has_failed = with_tasks(main, |tasks| {
                tasks.has_only_reported_errors = tasks.has_failed_task;
                tasks.has_failed_task
            });
            if has_failed {
                Err(TASK_FAILED.into())
            } else {
                Ok(())
            }
        });
        release_all(main);
        result
    }
}

/// Lets go of everything that a script has left.
///
/// # Safety
/// As for [`run`].
unsafe fn release_all(main: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        let script = with_tasks(main, |tasks| {
            tasks.children.release();
            if let Some(parent) = &tasks.parent {
                parent.refuse_calls();
            }
            tasks.finish = None;
            tasks.script_error = None;
            tasks.script.take()
        });
        if let Some(script) = script {
            lua_unref(main, script.reference);
        }
        drop_turns(main);
    }
}

/// Takes away all turns, so that the script ends once the running coroutine does, if there is one. Raises nothing.
///
/// # Safety
/// `l` must be running a call, or be the idle main state.
pub(crate) unsafe fn drop_turns(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        for anchor in with_tasks(l, |tasks| tasks.schedule.end()) {
            release(l, anchor);
        }
    }
}

/// # Safety
/// As for [`run`].
unsafe fn run_turns(main: *mut lua_State) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        loop {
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
            let end = with_tasks(main, |tasks| tasks.schedule.end_of_round());
            while let Some(turn) = with_tasks(main, |tasks| tasks.schedule.next(end)) {
                run_turn(main, turn)?;
            }
        }
    }
}

/// Fails if there is no memory for it, if a limit has stopped the script, or if the main part has ended with an error and nothing is left to do.
///
/// # Safety
/// As for [`run`].
unsafe fn run_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        protect_turn(main, turn)?;
        // Such as while the text of an error was made. The limiter tells the reason.
        if with_tasks(main, |tasks| tasks.limiter.was_stopped()) {
            return Err("the script was stopped".into());
        }
        with_tasks(main, |tasks| tasks.script_error.take()).map_or(Ok(()), Err)
    }
}

/// # Safety
/// As for [`with_tasks`].
unsafe fn report(l: *mut lua_State, error: &str) {
    // SAFETY: as above.
    let report = unsafe {
        with_tasks(l, |tasks| {
            tasks.has_failed_task = true;
            tasks.report.clone()
        })
    };
    abort_on_panic(|| report(error));
}

/// Takes a turn in a protected call. Fails if there is no memory for that. What the turn itself does is recorded.
///
/// # Safety
/// As for [`run`].
unsafe fn protect_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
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
        result
    }
}

fn cannot_wait(error: &std::io::Error) -> Error {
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
        let count = push_anchored(l, anchor);
        debug_assert_eq!(
            lua_costatus(l, coroutine),
            LUA_COSUS,
            "a coroutine that has ended still has a turn"
        );
        move_arguments(l, coroutine, count);
        lua_settop(l, 1);
        with_tasks(l, |tasks| tasks.finish = finish);
        set_waiting(coroutine, false);
        resume_with_finalizers(l, coroutine, count);
    }
}

/// Luau's `lua_resume`, but if the coroutine needs more memory than the limit, the error names its line.
///
/// # Safety
/// `l` must be running a protected call. The coroutine must be alive, and have as many arguments on its stack.
unsafe fn resume_within_limits(l: *mut lua_State, coroutine: Coroutine, arguments: c_int) -> c_int {
    // SAFETY: as above.
    unsafe {
        let limiter = with_tasks(l, |tasks| tasks.limiter.clone());
        let before = limiter.attribute_memory_to(coroutine);
        let status = lua_resume(coroutine, l, arguments);
        limiter.restore_memory_attribution(before);
        status
    }
}

/// Resumes a coroutine until it waits or ends, and then runs what it left for its end.
///
/// # Safety
/// As for [`resume_within_limits`]. The coroutine must also be on top of the stack of `l`, which must have room for a few values. It must be suspended, or
/// have ended: then Luau does not run it, and the error is that it cannot be resumed.
unsafe fn resume_with_finalizers(l: *mut lua_State, coroutine: Coroutine, arguments: c_int) {
    // SAFETY: as above.
    unsafe {
        let status = resume_within_limits(l, coroutine, arguments);
        settle(l, coroutine, status);
    }
}

/// Does what is due when a coroutine stops running. If it has ended, that is to run what it left for its end, and to tell of its error.
///
/// # Safety
/// The status must be what [`resume_within_limits`] has just returned for this coroutine, and what it left on its stack must still be there. The
/// coroutine must also be on top of the stack of `l`, which must have room for a few values.
unsafe fn settle(l: *mut lua_State, mut coroutine: Coroutine, mut status: c_int) {
    // SAFETY: as above. Each round leaves as much on `l` as there was.
    unsafe {
        // An error, while there is one, is above it.
        let coroutine_index = lua_gettop(l);
        while status != LUA_YIELD && status != LUA_BREAK {
            // Not so if it could not be resumed at all, such as with too many inside each other.
            let has_ended = status == LUA_OK || lua_costatus(l, coroutine) == LUA_COERR;
            // Before it is retired. Only what the loop itself has resumed is the last thing to do.
            let can_be_result = lua_mainthread(l) == l && is_script(l, coroutine);
            if has_ended {
                retire(l, coroutine);
            }
            let has_finalizers = has_ended && lua_hasfinalizers(coroutine) != 0;
            let stack = if status != LUA_OK && with_tasks(l, |tasks| tasks.shows_stack) {
                stack_lines(coroutine)
            } else {
                String::new()
            };
            if status != LUA_OK {
                lua_xmove(coroutine, l, 1);
                if has_finalizers {
                    lua_pushvalue(l, -1);
                    lua_xmove(l, coroutine, 1);
                }
            }
            let mut arguments = 0;
            if has_finalizers {
                (coroutine, arguments) = make_finalizer(l, coroutine);
                lua_replace(l, coroutine_index);
            }
            if status != LUA_OK {
                // Only now, because telling of it can run a part of the script. And not later, because the finalizers may never finish.
                record_failure(l, can_be_result && !has_finalizers, &stack);
                lua_settop(l, -2);
            }
            if !has_finalizers {
                if status == LUA_OK {
                    // With its results on the stack, it would count as suspended.
                    lua_settop(coroutine, 0);
                }
                return;
            }
            status = resume_within_limits(l, coroutine, arguments);
        }
        if status == LUA_YIELD {
            // Nobody wants what it yields. What a function left there while it waits is below that.
            lua_settop(coroutine, 0);
        }
    }
}

/// Leaves a coroutine on top of the stack that runs what this one has left for its end, which may wait. If that fails, it is with an
/// error of its own. Returns the new one, and how many arguments it has. This one has nothing left then.
///
/// # Safety
/// `l` must be running a protected call, with room for two more values. The coroutine must have ended, with finalizers.
unsafe fn make_finalizer(l: *mut lua_State, coroutine: Coroutine) -> (Coroutine, c_int) {
    // SAFETY: as above.
    unsafe {
        let finalizer = lua_newthread(l);
        (finalizer, move_finalizers(l, coroutine, finalizer))
    }
}

/// For the error on top of the stack, which a coroutine did not catch. `stack` follows its text. If `can_be_result`, and nothing is
/// left to do, it is the result of the script. Otherwise it is reported now, because what is left can go on for long.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
unsafe fn record_failure(l: *mut lua_State, can_be_result: bool, stack: &str) {
    // SAFETY: as above.
    unsafe {
        // What a limit stops can be any coroutine, and it ends all. The limiter tells the reason.
        if with_tasks(l, |tasks| tasks.limiter.was_stopped()) {
            return;
        }
        let (mut text, finalizer) = text_of_error(l);
        text.push_str(stack);
        if let Some(Turn {
            coroutine, anchor, ..
        }) = finalizer
        {
            // If it ran at once, an error of it that leaves something again when it is shown, and so on, would fill the stack of the thread.
            with_tasks(l, |tasks| tasks.schedule.add(coroutine, anchor));
        }
        if can_be_result && with_tasks(l, |tasks| tasks.schedule.is_empty()) {
            with_tasks(l, |tasks| tasks.script_error = Some(text));
        } else {
            report(l, &text);
        }
    }
}

/// How the error on top of the stack shows itself. A script can have a part in that, which runs in a coroutine of its own. Also returns the turn that
/// runs what that part has left for its end.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
unsafe fn text_of_error(l: *mut lua_State) -> (String, Option<Turn>) {
    unsafe extern "C-unwind" fn show(l: *mut lua_State) -> c_int {
        // SAFETY: called by Luau, with the error.
        unsafe { luaL_tolstring(l, 1, ptr::null_mut()) };
        1
    }
    // SAFETY: as above. The stack keeps the new state alive, which has room for a few values.
    unsafe {
        let formatter = lua_newthread(l);
        lua_pushcclosurek(l, Some(show), c"show".as_ptr(), 0, None);
        lua_pushvalue(l, -3);
        lua_xmove(l, formatter, 2);
        // Unlike a protected call, this counts on from `l`: what shows an error can fail with an error that shows itself, and so on. It
        // cannot wait, because `luaL_tolstring` calls the script. If it fails, there is the error of that instead, which need not be a text.
        resume_within_limits(l, formatter, 1);
        let text = if lua_type(formatter, -1) == LUA_TSTRING {
            text_at(formatter, -1)
        } else {
            "an error that cannot be shown".into()
        };
        retire(l, formatter);
        let finalizer =
            (lua_hasfinalizers(formatter) != 0).then(|| prepare_finalizers(l, formatter));
        lua_settop(formatter, 0);
        lua_settop(l, -2);
        (text, finalizer)
    }
}

/// Returns the turn of a new coroutine that runs what this one has left for its end.
///
/// # Safety
/// As for [`make_finalizer`], but with room for a few values. The turn must be taken or added to the schedule.
unsafe fn prepare_finalizers(l: *mut lua_State, coroutine: Coroutine) -> Turn {
    // SAFETY: as above.
    unsafe {
        let (finalizer, arguments) = make_finalizer(l, coroutine);
        let index = lua_gettop(l);
        // Its function stays on its own stack, as for each coroutine that has not started.
        luaL_checkstack(l, arguments, c"arguments".as_ptr());
        lua_xmove(finalizer, l, arguments);
        let anchor = anchor_with_arguments(l, index);
        lua_settop(l, -2);
        Turn {
            coroutine: finalizer,
            anchor,
            finish: None,
        }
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
/// [`finish_wait_for_call`] as its continuation. Its arguments stay on the stack until then, which is after the end of the call: the schedule
/// drops that before anything resumes or closes the coroutine.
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
pub(crate) unsafe extern "C-unwind" fn finish_wait_for_call(l: *mut lua_State, _: c_int) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        lua_settop(l, 0);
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
        let expected = "task.defer: Expected a thread or function as the first argument.";
        let (coroutine, anchor) = prepare_to_schedule(l, 1, expected);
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
        let Some(seconds) = seconds_in_first_argument(l) else {
            let name = CStr::from_ptr(luaL_typename(l, 1)).to_string_lossy();
            raise(l, &format!("invalid type {name} passed into task.delay"));
        };
        let duration = clamped_duration(seconds);
        // Lute's words, which name the wrong function.
        let expected = "can only pass threads or functions to task.spawn";
        let (coroutine, anchor) = prepare_to_schedule(l, 2, expected);
        let time = Instant::now() + duration;
        with_tasks(l, |tasks| tasks.schedule.add_at(time, coroutine, anchor));
    }
    1
}

unsafe extern "C-unwind" fn wait(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        // As in Lute, anything else is no time.
        let duration = clamped_duration(seconds_in_first_argument(l).unwrap_or(0.0));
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

/// Nothing if it is neither a number nor a duration. As in Lute, any other userdata is an error.
///
/// # Safety
/// `l` must be running a call.
unsafe fn seconds_in_first_argument(l: *mut lua_State) -> Option<f64> {
    // SAFETY: as above. Luau copies the text.
    unsafe {
        match lua_type(l, 1) {
            LUA_TNUMBER => Some(luaL_checknumber(l, 1)),
            LUA_TUSERDATA => Some(
                seconds_of_duration(l, 1)
                    .unwrap_or_else(|| luaL_typeerrorL(l, 1, c"duration".as_ptr())),
            ),
            _ => None,
        }
    }
}

/// Whole milliseconds, as in Lute. NaN and what is below 0 are none. 30 years are as good as for ever, and still a time that every system has.
fn clamped_duration(seconds: f64) -> Duration {
    const LONGEST: u64 = 1_000_000_000_000;

    Duration::from_millis(((seconds * 1000.0) as u64).min(LONGEST))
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

/// Anchors the function or coroutine that is this argument, with those behind it as its own. Leaves the coroutine on top.
/// Refuses one that is scheduled already, because two reasons to resume it would each take the other's turn. As in Lute, one that has ended can get any number of turns: see [`stand_in_for_ended`].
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
        // First, because its finalizers can run before it loses the turn that it still has.
        if has_ended(l, coroutine) {
            return stand_in_for_ended(l, argument);
        }
        if with_tasks(l, |tasks| tasks.schedule.contains(coroutine)) {
            raise(l, "this coroutine is already waiting or deferred");
        }
        (coroutine, anchor_with_arguments(l, argument))
    }
}

/// Another coroutine for a turn of the one that is this argument, which has ended. When it has that turn, it resumes the ended one with the arguments behind it, which is an
/// error. As in Lute, nothing happens instead for one that has returned or was closed if there are no arguments. Leaves the argument on top.
///
/// Unlike in Lute, the ended one gets the arguments only then. With them, Luau would count it as suspended until its turn.
///
/// # Safety
/// `l` must be running a call.
unsafe fn stand_in_for_ended(l: *mut lua_State, argument: c_int) -> (Coroutine, Anchor) {
    unsafe extern "C-unwind" fn resume_ended(l: *mut lua_State) -> c_int {
        const PACKED: c_int = 1;
        const COUNT: c_int = 2;

        // SAFETY: called by Luau, with what is packed below. Luau refuses to resume a coroutine that has ended, which leaves an error on it as if it had failed
        // with that.
        unsafe {
            let count = luaL_checknumber(l, COUNT) as c_int;
            lua_rawgeti(l, PACKED, 1);
            let ended = lua_tothread(l, -1);
            if lua_costatus(l, ended) == LUA_COERR {
                resume_with_finalizers(l, ended, 0);
            } else if count > 0 {
                if lua_checkstack(ended, count) == 0 {
                    raise(l, "too many arguments to resume");
                }
                for place in 2..=count + 1 {
                    lua_rawgeti(l, PACKED, place);
                    lua_xmove(l, ended, 1);
                }
                resume_with_finalizers(l, ended, count);
            }
        }
        0
    }
    // SAFETY: as above. Once the arguments are packed, there is room for a few values.
    unsafe {
        let count = pack(l, argument);
        let stand_in = lua_newthread(l);
        lua_pushcclosurek(l, Some(resume_ended), c"resume".as_ptr(), 0, None);
        lua_xmove(l, stand_in, 1);
        lua_pushvalue(l, argument);
        lua_pushnumber(l, count.into());
        let anchor = anchor_with_arguments(l, argument + 1);
        lua_rawgeti(l, argument, 1);
        lua_replace(l, argument);
        lua_settop(l, argument);
        (stand_in, anchor)
    }
}

/// # Safety
/// Both must be alive, and of the same VM.
unsafe fn has_ended(l: *mut lua_State, coroutine: Coroutine) -> bool {
    // SAFETY: as above.
    [LUA_COFIN, LUA_COERR].contains(&unsafe { lua_costatus(l, coroutine) })
}

/// Anchors the running coroutine, and leaves its stack as it is, because an async call borrows its arguments from there. It gives up any other turn that it had, because one that was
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

/// The one way out for a coroutine, however it ends: it returned or failed, whoever had resumed it, or it is about to be closed. Takes its turn
/// away, and drops the call that it waits for, before Luau touches its stack. `Tasks` has the only
/// copy of all that and gives it away, so nothing is released twice, and a call or time that comes later finds nobody. Raises nothing.
///
/// # Safety
/// As for [`unschedule`]. Something other than `Tasks` must keep the coroutine alive, and nothing may go on with it.
pub(crate) unsafe fn retire(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        unschedule(l, coroutine);
        set_waiting(coroutine, false);
        let script = with_tasks(l, |tasks| {
            tasks.script.take_if(|script| script.coroutine == coroutine)
        });
        if let Some(script) = script {
            // Its tasks can go on for long, and what it had is not needed for that.
            lua_unref(l, script.reference);
        }
    }
}

/// # Safety
/// As for [`with_tasks`].
unsafe fn is_script(l: *mut lua_State, coroutine: Coroutine) -> bool {
    // SAFETY: as above.
    unsafe {
        with_tasks(l, |tasks| {
            tasks
                .script
                .is_some_and(|script| script.coroutine == coroutine)
        })
    }
}

/// Takes away the turn of a coroutine that goes on in another way. For one that ends, there is [`retire`]. Raises nothing.
///
/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks, and be running a call or be the idle main state.
unsafe fn unschedule(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        if let Some(anchor) = with_tasks(l, |tasks| tasks.schedule.remove(coroutine)) {
            release(l, anchor);
        }
    }
}

/// Anchors the coroutine at this index, with the values above it as its arguments. Leaves only the coroutine there.
///
/// # Safety
/// `l` must be running a call. The index must be positive, and that of a coroutine.
unsafe fn anchor_with_arguments(l: *mut lua_State, index: c_int) -> Anchor {
    // SAFETY: as above.
    unsafe {
        let arguments = lua_gettop(l) - index;
        if arguments > 0 {
            pack(l, index);
        }
        let reference = lua_ref(l, index);
        if arguments > 0 {
            lua_rawgeti(l, index, 1);
            lua_remove(l, index);
        }
        Anchor {
            reference,
            arguments,
        }
    }
}

/// Replaces the value at this index and those above it by a table that has them. Returns how many are above it.
///
/// # Safety
/// `l` must be running a call. The index must be positive, and that of a value.
unsafe fn pack(l: *mut lua_State, index: c_int) -> c_int {
    // SAFETY: as above.
    unsafe {
        let above = lua_gettop(l) - index;
        luaL_checkstack(l, 1, c"arguments".as_ptr());
        lua_createtable(l, above + 1, 0);
        lua_insert(l, index);
        for place in (1..=above + 1).rev() {
            lua_rawseti(l, index, place);
        }
        above
    }
}

/// Leaves only the coroutine and its arguments on the stack, as they were for [`anchor_with_arguments`]. Returns how many arguments there are.
///
/// # Safety
/// `l` must be running a call, with an empty stack. The anchor must not be used again.
unsafe fn push_anchored(l: *mut lua_State, anchor: Anchor) -> c_int {
    // SAFETY: as above.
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
        count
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
