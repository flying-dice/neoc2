//! Tasks: Luau coroutines that wait without holding each other up. [`run`] runs a script with all of its tasks. The only loop is in
//! [`run_turns`], which resumes them one after the other.
//!
//! This works as Lute's `task.cpp` and `runtime.cpp` do inside, so that scripts find no difference: what a coroutine is resumed with goes onto its own stack at once, it can have any number of turns, and
//! nobody but its own end takes one from it. So a script can mix these up, and gets the same mixture as in Lute. Where Lute would read below the stack of a coroutine then, it gets fewer values here.
//!
//! An error may only be raised on the state that is running a call. So whatever can raise one, such as making a table,
//! happens there, and values are then moved to the coroutine, which never raises.

use std::{
    ffi::{CStr, c_int, c_void},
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
    schedule::{Call, CallId, Coroutine, Finish, ResumeWith, Schedule, Turn},
    state::{NativeFunction, abort_on_panic, finish_call, raise, text_of_error},
    tags::userdata::HASH,
    time::seconds_of_duration,
    vm::{Error, Offer, protect},
};

pub(crate) struct Tasks {
    pub limiter: Rc<Limiter>,
    schedule: Schedule,
    /// What the call has returned that the coroutine which is about to go on waits for.
    finish: Option<Finish>,
    /// The error of the last turn, if nothing was left to do after that. So it is the result.
    last_error: Option<String>,
    /// In Lute, a timer that has run out counts as something left to do until after the next turn. So the error of a script that has waited for a time just before is not `last_error`.
    has_open_timer: bool,
    /// Tells of an error that nothing caught, when it happens, unless it is `last_error`.
    pub report: Rc<dyn Fn(&str)>,
    /// Whether the text of an error has the lines of the stack.
    pub shows_stack: bool,
    /// Makes the VMs of `vm.create`, if scripts can have some.
    pub new_child: Option<NewVm>,
    /// Those of the script that runs, and released ones that may not have ended yet.
    pub children: Children,
    /// Where the calls come from if this is such a VM itself.
    pub parent: Option<Rc<Parent>>,
}

impl Tasks {
    pub fn new(limiter: Rc<Limiter>) -> Self {
        Self {
            limiter,
            schedule: Schedule::default(),
            finish: None,
            last_error: None,
            has_open_timer: false,
            // Nothing can be done if nobody can read it.
            report: Rc::new(|error| drop(writeln!(io::stderr(), "{error}"))),
            shows_stack: false,
            new_child: None,
            children: Children::default(),
            parent: None,
        }
    }
}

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
/// All as in Lute, also for coroutines that get more than one turn, or that something else resumes while they wait: they go on early then, with what they get from that, and once more when
/// the wait is over, wherever they are then. `coroutine.close` ends a coroutine, but the script still goes on until its time has come or its call has finished.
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
            Offer::without_integers(c"deferSelf", function(defer_self)),
            Offer::without_integers(c"delay", function(delay)),
            Offer::without_integers(c"wait", function(wait)),
        ]
    }
}

/// # Safety
/// `l` must be running a protected call in a VM where nothing has run, and `tasks` must live as long as the VM. From now on,
/// only `with_tasks` may use it while a script runs, and only `Vm` while it is idle.
pub(crate) unsafe fn install(l: *mut lua_State, tasks: *mut Tasks) {
    // SAFETY: as above.
    unsafe { (*lua_callbacks(l)).userdata = tasks.cast() };
}

/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks. `ask` must not call what can raise an error or run a script, which could come
/// back here. It may ask for the status of a coroutine.
pub(crate) unsafe fn with_tasks<R>(l: *mut lua_State, ask: impl FnOnce(&mut Tasks) -> R) -> R {
    // SAFETY: as above, so nothing else is using the tasks.
    abort_on_panic(|| ask(unsafe { &mut *(*lua_callbacks(l)).userdata.cast::<Tasks>() }))
}

/// Runs a script and everything that it starts. When this returns, no turn or call of it is left. Work that a call has given to
/// another thread can go on there. As in Lute, it has failed only if the last thing that ran has.
///
/// # Safety
/// `main` must be the idle main state of a VM with [`install`]ed tasks. The script must be a new state of it with a function
/// and `count` arguments on top, and the reference one to it, which this releases.
pub(crate) unsafe fn run(
    main: *mut lua_State,
    coroutine: Coroutine,
    reference: c_int,
    count: c_int,
) -> Result<(), Error> {
    // SAFETY: as above.
    unsafe {
        with_tasks(main, |tasks| {
            tasks.schedule.add(Turn {
                coroutine,
                reference,
                resume_with: ResumeWith::Values(count),
            });
        });
        let result = run_turns(main);
        with_tasks(main, |tasks| {
            tasks.children.release();
            if let Some(parent) = &tasks.parent {
                parent.refuse_calls();
            }
        });
        drop_turns(main);
        result
    }
}

/// Takes away all turns, so that the script ends once the running coroutine does, if there is one. Raises nothing.
///
/// # Safety
/// `l` must be running a call, or be the idle main state.
pub(crate) unsafe fn drop_turns(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        for reference in with_tasks(l, |tasks| tasks.schedule.end()) {
            lua_unref(l, reference);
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
            let ready = with_tasks(main, |tasks| {
                let end = tasks.limiter.deadline();
                tasks.schedule.wait_for_turns(end)
            })
            .map_err(|error| cannot_wait(&error))?;
            let has_open_timer = ready
                .iter()
                .any(|turn| !matches!(turn.resume_with, ResumeWith::ResultOf(..)));
            with_tasks(main, |tasks| tasks.has_open_timer = has_open_timer);
            for turn in ready {
                accept_turn(main, turn)?;
            }
            let round = with_tasks(main, |tasks| tasks.schedule.round());
            // What has its turn is stopped in it, so that the error names its line.
            if round == 0 && with_tasks(main, |tasks| tasks.limiter.is_too_late()) {
                return Err("the time was up while the script waited".into());
            }
            for _ in 0..round {
                let Some(turn) = with_tasks(main, |tasks| tasks.schedule.next()) else {
                    // The script has ended.
                    break;
                };
                run_turn(main, turn)?;
                with_tasks(main, |tasks| tasks.has_open_timer = false);
            }
        }
    }
}

/// Adds what has waited until now to the turns. As in Lute, one that has ended meanwhile gets no turn, but what it waited for is left on its stack all the same.
///
/// # Safety
/// As for [`run`].
unsafe fn accept_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as for `run`. The reference keeps the coroutine alive.
    unsafe {
        if lua_isthreadreset(turn.coroutine) == 0 {
            with_tasks(main, |tasks| tasks.schedule.add(turn));
            return Ok(());
        }
        protect_turn(main, turn, |l, coroutine, resume_with| {
            give(l, coroutine, resume_with);
        })
    }
}

/// Fails if there is no memory for it, if a limit has stopped the script, or if it has failed and nothing is left to do.
///
/// # Safety
/// As for [`run`].
unsafe fn run_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        protect_turn(main, turn, |l, coroutine, resume_with| {
            take_turn(l, coroutine, resume_with);
        })?;
        // Such as while the text of an error was made. The limiter tells the reason.
        if with_tasks(main, |tasks| tasks.limiter.was_stopped()) {
            return Err("the script was stopped".into());
        }
        with_tasks(main, |tasks| tasks.last_error.take()).map_or(Ok(()), Err)
    }
}

/// # Safety
/// As for [`with_tasks`].
unsafe fn report(l: *mut lua_State, error: &str) {
    // SAFETY: as above.
    let report = unsafe { with_tasks(l, |tasks| tasks.report.clone()) };
    abort_on_panic(|| report(error));
}

/// Does this for a turn in a protected call, with the coroutine as the only value on the stack. Fails if there is no memory for that.
///
/// # Safety
/// As for [`run`]. `body` must be sound for that.
unsafe fn protect_turn(
    main: *mut lua_State,
    turn: Turn,
    body: impl Fn(*mut lua_State, Coroutine, ResumeWith),
) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        let mut resume_with = Some(turn.resume_with);
        let mut is_referenced = true;
        let result = protect(main, |l| {
            lua_rawgeti(l, LUA_REGISTRYINDEX, turn.reference);
            if lua_type(l, 1) == LUA_TTABLE {
                lua_rawgeti(l, 1, 1);
                lua_replace(l, 1);
            }
            // Before it runs, so that this is not what keeps it.
            lua_unref(l, turn.reference);
            is_referenced = false;
            if let Some(resume_with) = resume_with.take() {
                body(l, turn.coroutine, resume_with);
            }
        });
        if is_referenced {
            // There was no memory for the protected call.
            lua_unref(main, turn.reference);
        }
        result
    }
}

fn cannot_wait(error: &std::io::Error) -> Error {
    format!("cannot wait for anything: {error}")
}

/// # Safety
/// `l` must be the main state, running a protected call, with only the coroutine on its stack.
unsafe fn take_turn(l: *mut lua_State, coroutine: Coroutine, resume_with: ResumeWith) {
    // SAFETY: as above.
    unsafe {
        if lua_costatus(l, coroutine) == LUA_COFIN {
            return;
        }
        match resume_with {
            // It is still in this call, and takes the result from there, so that an error has its line.
            ResumeWith::ResultOf(id, finish) if call_of(coroutine) == Some(id) => {
                with_tasks(l, |tasks| tasks.finish = Some(finish));
                resume_with_finalizers(l, coroutine, 0);
                // It was left there if the coroutine could not go on.
                with_tasks(l, |tasks| tasks.finish = None);
            }
            other => match give(l, coroutine, other) {
                Given::Values(count) => resume_with_finalizers(l, coroutine, count),
                Given::Error => {
                    // The call that it is in never goes on.
                    set_call(coroutine, None);
                    let status = within_limits(l, coroutine, || lua_resumeerror(coroutine, l));
                    settle(l, coroutine, status);
                }
            },
        }
    }
}

/// What [`give`] has left on top of the stack of a coroutine.
enum Given {
    /// So many are there.
    Values(c_int),
    Error,
}

/// Returns what `Tasks::finish` gives, or raises its error, outside the coroutine that waited for it.
unsafe extern "C-unwind" fn results_of_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, on the main state, which is in no call that waits.
    unsafe { finish_wait_for_call(l, LUA_OK) }
}

/// Leaves what a coroutine is to be resumed with on its stack.
///
/// # Safety
/// `l` must be running a call, with room for a few values. The coroutine must be alive.
unsafe fn give(l: *mut lua_State, coroutine: Coroutine, resume_with: ResumeWith) -> Given {
    // SAFETY: as above.
    unsafe {
        match resume_with {
            // Another turn can have taken some, as in Lute, which then reads what is below its stack.
            ResumeWith::Values(count) => Given::Values(count.min(lua_gettop(coroutine))),
            ResumeWith::SecondsSince(start) => {
                make_room(l, coroutine, 1);
                // Lute counts in whole milliseconds.
                let milliseconds = start.elapsed().as_millis();
                lua_pushnumber(coroutine, milliseconds as f64 / 1000.0);
                Given::Values(1)
            }
            ResumeWith::ResultOf(_, finish) => {
                let top = lua_gettop(l);
                with_tasks(l, |tasks| tasks.finish = Some(finish));
                lua_pushcclosurek(l, Some(results_of_call), ptr::null(), 0, None);
                let status = lua_pcall(l, 0, LUA_MULTRET, 0);
                let count = lua_gettop(l) - top;
                make_room(l, coroutine, count);
                lua_xmove(l, coroutine, count);
                if status == LUA_OK {
                    Given::Values(count)
                } else {
                    Given::Error
                }
            }
        }
    }
}

/// Runs one of Luau's functions that resume a coroutine, but if that needs more memory than the limit, the error names its line.
///
/// # Safety
/// `l` must be running a protected call. The coroutine must be alive.
unsafe fn within_limits(
    l: *mut lua_State,
    coroutine: Coroutine,
    resume: impl FnOnce() -> c_int,
) -> c_int {
    // SAFETY: as above.
    unsafe {
        let limiter = with_tasks(l, |tasks| tasks.limiter.clone());
        let before = limiter.attribute_memory_to(coroutine);
        let status = resume();
        limiter.restore_memory_attribution(before);
        status
    }
}

/// Resumes a coroutine until it waits or ends, and then runs what it left for its end.
///
/// # Safety
/// `l` must be running a protected call, with the coroutine on top of its stack and room for a few values. The coroutine must have as many arguments on its stack. It need not be suspended: then Luau
/// does not run it, and the error is that it cannot be resumed.
unsafe fn resume_with_finalizers(l: *mut lua_State, coroutine: Coroutine, arguments: c_int) {
    // SAFETY: as above.
    unsafe {
        let status = within_limits(l, coroutine, || lua_resume(coroutine, l, arguments));
        settle(l, coroutine, status);
    }
}

/// Does what is due when a coroutine stops running. If it has ended, that is to run what it left for its end, and to tell of its error.
///
/// # Safety
/// The status must be what [`within_limits`] has just returned for this coroutine, and what it left on its stack must still be there. The
/// coroutine must also be on top of the stack of `l`, which must have room for a few values.
unsafe fn settle(l: *mut lua_State, mut coroutine: Coroutine, mut status: c_int) {
    // SAFETY: as above. Each round leaves as much on `l` as there was.
    unsafe {
        let coroutine_index = lua_gettop(l);
        // Only what the loop itself has resumed is the last thing to do.
        let is_turn = lua_mainthread(l) == l;
        while status != LUA_YIELD && status != LUA_BREAK {
            // Not so if it could not be resumed at all, such as with too many inside each other.
            let has_ended = status == LUA_OK || lua_costatus(l, coroutine) == LUA_COERR;
            let has_finalizers = has_ended && lua_hasfinalizers(coroutine) != 0;
            let error = (status != LUA_OK).then(|| text_of_failure(l, coroutine));
            let mut arguments = 0;
            if has_finalizers {
                (coroutine, arguments) = make_finalizer(l, coroutine);
                lua_replace(l, coroutine_index);
            }
            // Before the finalizers run, because they may never finish.
            if let Some(error) = error {
                record_failure(l, is_turn && !has_finalizers, error);
            }
            if !has_finalizers {
                // As in Lute, its results or its error stay on its stack.
                return;
            }
            status = within_limits(l, coroutine, || lua_resume(coroutine, l, arguments));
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

/// How the error shows itself that is on top of the stack of a coroutine that has failed. As in Lute, only texts and numbers do.
///
/// # Safety
/// `l` must be running a call, with room for a few values. The coroutine must be alive.
unsafe fn text_of_failure(l: *mut lua_State, coroutine: Coroutine) -> String {
    // SAFETY: as above.
    unsafe {
        lua_xpush(coroutine, l, -1);
        let text = text_of_error(l, lua_gettop(l)).unwrap_or_default();
        lua_settop(l, -2);
        let mut text = String::from_utf8_lossy(&text).into_owned();
        if with_tasks(l, |tasks| tasks.shows_stack) {
            text = format!("{text}\nstacktrace:\n{}", stack_lines(coroutine));
        }
        text
    }
}

/// For an error that a coroutine did not catch. If it `can_be_result`, and nothing is
/// left to do, it is the result of the script. Otherwise it is reported now, because what is left can go on for long.
///
/// # Safety
/// As for [`with_tasks`].
unsafe fn record_failure(l: *mut lua_State, can_be_result: bool, error: String) {
    // SAFETY: as above.
    unsafe {
        // What a limit stops can be any coroutine, and it ends all. The limiter tells the reason.
        if with_tasks(l, |tasks| tasks.limiter.was_stopped()) {
            return;
        }
        let is_last = with_tasks(l, |tasks| {
            tasks.schedule.is_empty() && !tasks.has_open_timer
        });
        if can_be_result && is_last {
            with_tasks(l, |tasks| tasks.last_error = Some(error));
        } else {
            report(l, &error);
        }
    }
}

/// # Safety
/// `l` must be running a call. The coroutine must be alive.
unsafe fn make_room(l: *mut lua_State, coroutine: Coroutine, count: c_int) {
    // SAFETY: as above.
    unsafe {
        if lua_checkstack(coroutine, count) == 0 {
            raise(
                l,
                "Not enough stack space to push arguments to child thread",
            );
        }
    }
}

/// Starts to wait for an async Rust function. The C function that calls this must return the result at once, and must have
/// [`finish_wait_for_call`] as its continuation. Its arguments are kept until the call has finished, also if something else resumes or closes the coroutine before.
///
/// # Safety
/// `l` must be running a call.
pub(crate) unsafe fn wait_for_call(l: *mut lua_State, call: Call) -> c_int {
    // SAFETY: as above. Luau gives each call room for a few values.
    unsafe {
        let reference = reference_with_arguments(l);
        lua_settop(l, 0);
        let id = with_tasks(l, |tasks| tasks.schedule.add_after(call, l, reference));
        // Otherwise `lua_yield` raises an error, and the call goes on without anybody in it, as in Lute.
        if lua_isyieldable(l) != 0 {
            set_call(l, Some(id));
        }
        lua_yield(l, 0)
    }
}

/// A reference to the running coroutine, or to a table with it and the arguments of its call.
///
/// # Safety
/// `l` must be running a call.
unsafe fn reference_with_arguments(l: *mut lua_State) -> c_int {
    // SAFETY: as above.
    unsafe {
        let arguments = lua_gettop(l);
        luaL_checkstack(l, 2, c"arguments".as_ptr());
        lua_pushthread(l);
        if arguments > 0 {
            lua_createtable(l, arguments + 1, 0);
            lua_insert(l, 1);
            // The coroutine is on top.
            lua_rawseti(l, 1, 1);
            for place in (2..=arguments + 1).rev() {
                lua_rawseti(l, 1, place);
            }
        }
        lua_ref(l, -1)
    }
}

/// # Safety
/// Only for Luau, when the coroutine that called [`wait_for_call`] is resumed, and for [`results_of_call`].
pub(crate) unsafe extern "C-unwind" fn finish_wait_for_call(l: *mut lua_State, _: c_int) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        set_call(l, None);
        match with_tasks(l, |tasks| tasks.finish.take()) {
            Some(finish) => {
                lua_settop(l, 0);
                finish_call(l, finish)
            }
            // Something else has resumed it, with these.
            None => lua_gettop(l),
        }
    }
}

/// The call of [`wait_for_call`] that this coroutine is in, if any.
///
/// # Safety
/// The coroutine must be alive.
unsafe fn call_of(coroutine: Coroutine) -> Option<CallId> {
    // SAFETY: as above.
    CallId::new(unsafe { lua_getthreaddata(coroutine) }.addr())
}

/// # Safety
/// The coroutine must be alive.
unsafe fn set_call(coroutine: Coroutine, id: Option<CallId>) {
    let mark: *mut c_void = ptr::without_provenance_mut(id.map_or(0, CallId::get));
    // SAFETY: as above. Nothing else uses this, and nobody follows the pointer.
    unsafe { lua_setthreaddata(coroutine, mark) };
}

pub(crate) unsafe extern "C-unwind" fn spawn(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let expected = "task.spawn: Expected a thread or function as the first argument.";
        resume_now(l, give_arguments(l, 1, expected))
    }
}

unsafe extern "C-unwind" fn resume(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let expected = "Expected a thread as the first argument.";
        if lua_type(l, 1) != LUA_TTHREAD {
            raise(l, expected);
        }
        resume_now(l, give_arguments(l, 1, expected))
    }
}

/// # Safety
/// As [`give_arguments`] has left `l`, with what it returned.
unsafe fn resume_now(l: *mut lua_State, scheduled: Scheduled) -> c_int {
    let Scheduled {
        coroutine,
        arguments,
        ..
    } = scheduled;
    // SAFETY: as above.
    unsafe {
        // They have their arguments already, as in Lute, so that one that has returned counts as suspended if there are some.
        let status = match lua_costatus(l, coroutine) {
            LUA_COSUS => None,
            LUA_CORUN => Some("running"),
            LUA_CONOR => Some("normal"),
            _ => Some("dead"),
        };
        if let Some(status) = status {
            raise(l, &format!("cannot resume thread with status {status}"));
        }
        resume_with_finalizers(l, coroutine, arguments);
    }
    1
}

unsafe extern "C-unwind" fn defer(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let expected = "task.defer: Expected a thread or function as the first argument.";
        let scheduled = give_arguments(l, 1, expected);
        let turn = scheduled.turn(l);
        with_tasks(l, |tasks| tasks.schedule.add(turn));
    }
    1
}

unsafe extern "C-unwind" fn defer_self(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        if lua_gettop(l) != 0 {
            raise(l, "task.deferSelf does not take any arguments");
        }
        lua_pushthread(l);
        let turn = Turn {
            coroutine: l,
            reference: lua_ref(l, -1),
            resume_with: ResumeWith::Values(0),
        };
        with_tasks(l, |tasks| tasks.schedule.add(turn));
        lua_yield(l, 0)
    }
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
        let scheduled = give_arguments(l, 2, expected);
        let turn = scheduled.turn(l);
        let time = Instant::now() + duration;
        with_tasks(l, |tasks| tasks.schedule.add_at(time, turn));
        // Lute returns what is below its stack.
        lua_pushvalue(l, scheduled.place);
    }
    1
}

unsafe extern "C-unwind" fn wait(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        // As in Lute, a value that is no time and no userdata is a time of 0.
        let duration = clamped_duration(seconds_in_first_argument(l).unwrap_or(0.0));
        lua_settop(l, 0);
        lua_pushthread(l);
        let now = Instant::now();
        let turn = Turn {
            coroutine: l,
            reference: lua_ref(l, -1),
            resume_with: ResumeWith::SecondsSince(now),
        };
        with_tasks(l, |tasks| tasks.schedule.add_at(now + duration, turn));
        lua_yield(l, 0)
    }
}

/// Nothing if it is neither a number nor a duration. As in Lute, any other userdata is an error, except the hash functions of `crypto`:
/// in Lute they are light userdata, and it only refuses full ones.
///
/// # Safety
/// `l` must be running a call.
unsafe fn seconds_in_first_argument(l: *mut lua_State) -> Option<f64> {
    // SAFETY: as above. Luau copies the text.
    unsafe {
        match lua_type(l, 1) {
            LUA_TNUMBER => Some(luaL_checknumber(l, 1)),
            LUA_TUSERDATA if lua_userdatatag(l, 1) != HASH => Some(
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

/// What [`give_arguments`] has made ready.
#[derive(Clone, Copy)]
struct Scheduled {
    coroutine: Coroutine,
    /// How many are on top of its stack.
    arguments: c_int,
    /// Where the coroutine is on the stack of the call.
    place: c_int,
}

impl Scheduled {
    /// # Safety
    /// `l` must still be as [`give_arguments`] has left it.
    unsafe fn turn(self, l: *mut lua_State) -> Turn {
        Turn {
            coroutine: self.coroutine,
            // SAFETY: as above.
            reference: unsafe { lua_ref(l, self.place) },
            resume_with: ResumeWith::Values(self.arguments),
        }
    }
}

/// Puts what is behind this argument on the stack of the coroutine that the argument is, or of a new one for a function. Raises `expected` if it is something else.
///
/// The steps are those of Lute. The coroutine can be the running one, which then has its arguments on top of its own stack, and so are they what the call returns.
///
/// # Safety
/// `l` must be running a call.
unsafe fn give_arguments(l: *mut lua_State, argument: c_int, expected: &str) -> Scheduled {
    // SAFETY: as above. `place` is that of a value that stays, and the coroutine is alive because it is there.
    unsafe {
        let arguments = lua_gettop(l) - argument;
        if lua_checkstack(l, 1) == 0 {
            raise(l, "Not enough stack space to create a new thread");
        }
        let (coroutine, first) = match lua_type(l, argument) {
            LUA_TTHREAD => {
                lua_pushvalue(l, argument);
                (lua_tothread(l, argument), argument + 1)
            }
            LUA_TFUNCTION => (lua_newthread(l), argument),
            _ => raise(l, expected),
        };
        let mut place = lua_gettop(l);
        make_room(l, coroutine, place - first);
        for index in first..place {
            lua_xpush(l, coroutine, index);
        }
        if coroutine != l {
            // Leaves room for more.
            lua_replace(l, argument);
            lua_settop(l, argument);
            place = argument;
        }
        Scheduled {
            coroutine,
            arguments,
            place,
        }
    }
}

#[cfg(test)]
mod tests;
