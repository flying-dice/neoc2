//! Tasks: Luau coroutines that wait without holding each other up. [`run`] runs a script with all of its tasks. The only loop is in
//! [`run_turns`], which resumes them one after the other.
//!
//! This works as Lute's `task.cpp` and `runtime.cpp` do inside, so that scripts find no difference: what a coroutine is resumed with goes onto its own stack at once, it can have any number of turns, and
//! nobody but its own end takes one from it. So a script can mix these up, and gets the same mixture as in Lute. Where Lute would read below the stack of a coroutine then, it gets fewer values here.
//!
//! An error may only be raised on the state that is running a call. So whatever can raise one, such as making a table,
//! happens there, and values are then moved to the coroutine, which never raises.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    mem::{self, MaybeUninit},
    ptr::{self, NonNull},
    rc::Rc,
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    child::{Children, NewVm, Parent},
    limits::Limiter,
    place::stack_lines,
    schedule::{Awaited, Call, Coroutine, Finish, ResumeWith, Schedule, Turn, Waited},
    state::{NativeFunction, abort_on_panic, finish_call, raise, text_of_error},
    tags::userdata::HASH,
    time::seconds_of_duration,
    typed::drop_quietly,
    vm::{Error, Offer, protect},
};

pub(crate) struct Tasks {
    pub limiter: Rc<Limiter>,
    schedule: Schedule,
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

/// A text of Luau that an async call borrows: an argument of the call. [`wait_for_call`] keeps it. Copies would be memory that Luau does not know of, which a script could fill with many
/// calls that wait.
pub struct KeptText<T: ?Sized>(NonNull<T>);

impl<T: ?Sized> KeptText<T> {
    /// # Safety
    /// The text must be an argument of the running call of Luau. What this returns may only be in the future that this call gives to [`wait_for_call`].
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
/// on top, and the reference one to it, which this releases.
pub(crate) unsafe fn run(
    main: *mut lua_State,
    coroutine: Coroutine,
    reference: c_int,
) -> Result<(), Error> {
    // SAFETY: as above.
    unsafe {
        with_tasks(main, |tasks| {
            tasks.schedule.add(Turn {
                coroutine,
                reference,
                resume_with: ResumeWith::Values(0),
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
                .any(|waited| !matches!(waited.result, Awaited::ResultOf(_)));
            with_tasks(main, |tasks| tasks.has_open_timer = has_open_timer);
            let mut ready = ready.into_iter();
            while let Some(waited) = ready.next() {
                if let Err(error) = give_turn(main, waited) {
                    for waited in ready {
                        lua_unref(main, waited.into_reference());
                    }
                    return Err(error);
                }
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

/// Leaves what a coroutine has waited for on its stack, and gives it a turn. As in Lute, one that was closed meanwhile only gets a turn for an error, but the values are there all the same.
/// Fails if there is no memory for them, or if a limit has stopped the script.
///
/// # Safety
/// As for [`run`].
unsafe fn give_turn(main: *mut lua_State, waited: Waited) -> Result<(), Error> {
    let Waited {
        coroutine,
        reference,
        result,
    } = waited;
    // SAFETY: as for `run`. The reference keeps the coroutine alive.
    unsafe {
        let was_closed = lua_isthreadreset(coroutine) != 0;
        let (given, reference) = match result {
            Awaited::Values(count) => (Ok(ResumeWith::Values(count)), reference),
            Awaited::SecondsSince(start) => (give_seconds(coroutine, start), reference),
            Awaited::ResultOf(finish) => give_results(main, coroutine, reference, finish),
        };
        match given {
            Ok(resume_with) if !(was_closed && matches!(resume_with, ResumeWith::Values(_))) => {
                with_tasks(main, |tasks| {
                    tasks.schedule.add(Turn {
                        coroutine,
                        reference,
                        resume_with,
                    });
                });
                Ok(())
            }
            other => {
                lua_unref(main, reference);
                other.map(drop)
            }
        }
    }
}

/// How long it has waited, in whole milliseconds as in Lute.
///
/// # Safety
/// The coroutine must be alive.
unsafe fn give_seconds(coroutine: Coroutine, start: Instant) -> Result<ResumeWith, Error> {
    // SAFETY: as above, and there is room.
    unsafe {
        if lua_checkstack(coroutine, 1) == 0 {
            return Err(NO_ROOM.into());
        }
        lua_pushnumber(coroutine, start.elapsed().as_millis() as f64 / 1000.0);
    }
    Ok(ResumeWith::Values(1))
}

/// Gives what an async call has returned, or its error. The reference is that of [`reference_with_arguments`]. The result has one that must be released instead.
///
/// # Safety
/// As for [`run`]. The coroutine must be the one of the reference.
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
        protect(main, |l| {
            lua_rawgeti(l, LUA_REGISTRYINDEX, reference);
            lua_rawgeti(l, 1, COROUTINE_IN_TABLE);
            // From now on, nothing keeps the arguments of the call but this stack.
            let table = mem::replace(&mut reference, lua_ref(l, -1));
            lua_unref(l, table);
            lua_rawgeti(l, 1, FIRST_UPVALUE_IN_TABLE);
            lua_insert(l, -2);
            lua_pushcclosurek(l, Some(results_of_call), ptr::null(), 2, None);
            lua_pushlightuserdatatagged(l, (&raw mut finish).cast(), 0);
            let status = lua_pcall(l, 1, LUA_MULTRET, 0);
            let count = lua_gettop(l) - 1;
            make_room(l, coroutine, count);
            lua_xmove(l, coroutine, count);
            given = match status {
                LUA_OK => ResumeWith::Values(count),
                _ => ResumeWith::Error,
            };
        })
    };
    drop_quietly(finish);
    // SAFETY: as above.
    let was_stopped = unsafe { with_tasks(main, |tasks| tasks.limiter.was_stopped()) };
    let result = result.and_then(|()| check_not_stopped(was_stopped));
    (result.map(|()| given), reference)
}

/// The limiter tells the reason.
fn check_not_stopped(was_stopped: bool) -> Result<(), Error> {
    if was_stopped {
        return Err("the script was stopped".into());
    }
    Ok(())
}

/// Fails if there is no memory for it, if a limit has stopped the script, or if it has failed and nothing is left to do.
///
/// # Safety
/// As for [`run`].
unsafe fn run_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        let mut is_referenced = true;
        let result = protect(main, |l| {
            lua_rawgeti(l, LUA_REGISTRYINDEX, turn.reference);
            // A turn can take long. Once the coroutine has ended or waits, this must not be what keeps it.
            lua_unref(l, turn.reference);
            is_referenced = false;
            take_turn(l, turn.coroutine, &turn.resume_with);
        });
        if is_referenced {
            // There was no memory for the protected call.
            lua_unref(main, turn.reference);
        }
        result?;
        let (was_stopped, last_error) = with_tasks(main, |tasks| {
            (tasks.limiter.was_stopped(), tasks.last_error.take())
        });
        check_not_stopped(was_stopped)?;
        last_error.map_or(Ok(()), Err)
    }
}

/// # Safety
/// As for [`with_tasks`].
unsafe fn report(l: *mut lua_State, error: &str) {
    // SAFETY: as above.
    let report = unsafe { with_tasks(l, |tasks| tasks.report.clone()) };
    abort_on_panic(|| report(error));
}

fn cannot_wait(error: &std::io::Error) -> Error {
    format!("cannot wait for anything: {error}")
}

/// # Safety
/// `l` must be the main state, running a protected call, with only the coroutine on its stack.
unsafe fn take_turn(l: *mut lua_State, coroutine: Coroutine, resume_with: &ResumeWith) {
    // SAFETY: as above.
    unsafe {
        if lua_costatus(l, coroutine) == LUA_COFIN {
            return;
        }
        // Other turns can have taken some of it, as in Lute, which then reads what is below the stack.
        let is_there = lua_gettop(coroutine);
        match resume_with {
            ResumeWith::Values(count) => {
                resume_with_finalizers(l, coroutine, is_there.min(*count));
            }
            ResumeWith::Error => {
                if is_there == 0 {
                    make_room(l, coroutine, 1);
                    lua_pushnil(coroutine);
                }
                let status = within_limits(l, coroutine, || lua_resumeerror(coroutine, l));
                settle(l, coroutine, status);
            }
        }
    }
}

/// The upvalues of [`results_of_call`]. The first is the name of the async function, as for every function that a [`State`](crate::State) can belong to.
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
    let mut function = MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. `f` only pushes the function.
    unsafe {
        lua_getinfo(l, 0, c"f".as_ptr(), function.as_mut_ptr());
        let function = lua_tocfunction(l, -1);
        lua_settop(l, -2);
        let is_it = function
            .is_some_and(|function| ptr::fn_addr_eq(function, results_of_call as lua_CFunction));
        is_it.then(|| lua_tothread(l, WAITING_COROUTINE))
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
/// coroutine must also be on the stack of `l`, which must have room for a few values. If a script has added some meanwhile, with `task.defer` on the coroutine that is `l`, they are above it.
unsafe fn settle(l: *mut lua_State, mut coroutine: Coroutine, mut status: c_int) {
    // SAFETY: as above. Each round leaves as much on `l` as there was.
    unsafe {
        // Where each finalizer goes, so that they do not pile up.
        let finalizer_index = lua_gettop(l);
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
                lua_replace(l, finalizer_index);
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

const NO_ROOM: &str = "Not enough stack space to push arguments to child thread";

/// # Safety
/// `l` must be running a call. The coroutine must be alive.
unsafe fn make_room(l: *mut lua_State, coroutine: Coroutine, count: c_int) {
    // SAFETY: as above.
    unsafe {
        if lua_checkstack(coroutine, count) == 0 {
            raise(l, NO_ROOM);
        }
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
        luaL_checkstack(l, 3, c"arguments".as_ptr());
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
        // `give_arguments` would take a function too.
        if lua_type(l, 1) != LUA_TTHREAD {
            raise(l, expected);
        }
        resume_now(l, give_arguments(l, 1, expected))
    }
}

/// # Safety
/// As [`give_arguments`] has left `l`, with what it returned.
unsafe fn resume_now(l: *mut lua_State, prepared: Prepared) -> c_int {
    let Prepared {
        coroutine,
        arguments,
        ..
    } = prepared;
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
        let prepared = give_arguments(l, 1, expected);
        let turn = Turn {
            coroutine: prepared.coroutine,
            reference: lua_ref(l, prepared.place),
            resume_with: ResumeWith::Values(prepared.arguments),
        };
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
        let turn = Turn {
            coroutine: l,
            reference: reference_to_running(l),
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
        let prepared = give_arguments(l, 2, expected);
        let waited = Waited {
            coroutine: prepared.coroutine,
            reference: lua_ref(l, prepared.place),
            result: Awaited::Values(prepared.arguments),
        };
        let time = Instant::now() + duration;
        with_tasks(l, |tasks| tasks.schedule.add_at(time, waited));
        // Lute returns what is below its stack.
        lua_pushvalue(l, prepared.place);
    }
    1
}

unsafe extern "C-unwind" fn wait(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        // As in Lute, a value that is no time and no userdata is a time of 0.
        let duration = clamped_duration(seconds_in_first_argument(l).unwrap_or(0.0));
        lua_settop(l, 0);
        let now = Instant::now();
        let waited = Waited {
            coroutine: l,
            reference: reference_to_running(l),
            result: Awaited::SecondsSince(now),
        };
        with_tasks(l, |tasks| tasks.schedule.add_at(now + duration, waited));
        lua_yield(l, 0)
    }
}

/// # Safety
/// `l` must be running a call, with room for one value.
unsafe fn reference_to_running(l: *mut lua_State) -> c_int {
    // SAFETY: as above.
    unsafe {
        lua_pushthread(l);
        let reference = lua_ref(l, -1);
        lua_settop(l, -2);
        reference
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
struct Prepared {
    coroutine: Coroutine,
    /// How many are on top of its stack.
    arguments: c_int,
    /// Where the coroutine is on the stack of the call.
    place: c_int,
}

/// Puts what is behind this argument on the stack of the coroutine that the argument is, or of a new one for a function. Raises `expected` if it is something else.
///
/// The steps are those of Lute. The coroutine can be the running one, which then has its arguments on top of its own stack, and so are they what the call returns.
///
/// # Safety
/// `l` must be running a call.
unsafe fn give_arguments(l: *mut lua_State, argument: c_int, expected: &str) -> Prepared {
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
        // One that has not stopped is in a C function, which counts on room for a few values of its own.
        let own = match lua_costatus(l, coroutine) {
            LUA_CORUN | LUA_CONOR => LUA_MINSTACK,
            _ => 0,
        };
        make_room(l, coroutine, place - first + own);
        for index in first..place {
            lua_xpush(l, coroutine, index);
        }
        if coroutine != l {
            // Leaves room for more.
            lua_replace(l, argument);
            lua_settop(l, argument);
            place = argument;
        }
        Prepared {
            coroutine,
            arguments,
            place,
        }
    }
}

#[cfg(test)]
mod tests;
