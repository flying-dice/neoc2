//! Tasks: Luau coroutines that wait without holding each other up. [`run`] runs a script with all of its tasks. The only loop is in
//! [`run_turns`], which resumes them one after the other.
//!
//! This works as Lute's `task.cpp` and `runtime.cpp` do inside, so that scripts find no difference: what a coroutine is resumed with goes onto its own stack at once, it can have any number of turns, and
//! nothing takes one away, not even its own end. So a script can mix these up, and gets the same mixture as in Lute. Where Lute would read below the stack of a coroutine then, it gets fewer values here.
//!
//! An error may only be raised on the state that is running a call. So whatever can raise one, such as making a table,
//! happens there, and values are then moved to the coroutine, which never raises.

use std::{
    any::Any,
    collections::{HashSet, TryReserveError},
    ffi::{CStr, c_int},
    io::{self, Write},
    mem, ptr,
    rc::Rc,
    time::Duration,
};

use luau_sys::*;

use crate::{
    child::{Children, NewVm, Parent},
    limits::Limiter,
    native::{NativeOffer, SharedThreads},
    place::{running_c_function, stack_lines},
    requests::{LateRequest, ON_STOPPED_IN_TABLE, Stopped},
    schedule::{Coroutine, EndedWait, ResumeWith, Schedule, Turn, WaitResult},
    state::{
        NO_MEMORY, NativeFunction, Returned, State, abort_on_panic, c_function, push_text, raise,
        raise_text, text_of_error,
    },
    tags::userdata::HASH,
    time::seconds_of_duration,
    vm::{Error, Offer, protect},
};

mod waiting;

pub use waiting::KeptText;
use waiting::give_turn;
pub(crate) use waiting::{coroutine_of_results, wait_for_call};

pub(crate) struct Tasks {
    pub limiter: Rc<Limiter>,
    schedule: Schedule,
    /// The error of the last turn, if nothing was left to do after that. So it is the result.
    last_error: Option<String>,
    /// In Lute, a timer that has run out counts as something left to do until after the next turn.
    has_open_timer: bool,
    /// Whether that was so when `last_error` happened. Then the script counts as one that has not failed.
    pub is_last_error_ignored: bool,
    /// Tells of an error that nothing caught, when it happens, unless it is `last_error`.
    pub report: Rc<dyn Fn(String)>,
    /// Whether the text of an error has the lines of the stack.
    pub shows_stack: bool,
    /// Makes the VMs of `vm.create`, if scripts can have some.
    pub new_child: Option<NewVm>,
    /// Those of the script that runs, and released ones that may not have ended yet.
    pub children: Children,
    /// Where the calls come from if this is such a VM itself.
    pub parent: Option<Rc<Parent>>,
    /// What [`State::keep_for_turn`](crate::State::keep_for_turn) got, until the turn is there that it is for.
    pub kept: Option<Box<dyn Any>>,
    /// All of the process, if there is none.
    pub shared_threads: Option<SharedThreads>,
    /// The functions of neoc that native modules can have.
    pub native_offers: &'static [NativeOffer],
    /// The arguments that the host gave the script that runs. Its own list, which is there until the run is over, and no copy, for which no limit of
    /// the VM would count. Only `Vm` changes this, before and after a run.
    pub script_arguments: *const [&'static [u8]],
    /// Luau's own `coroutine.resume`.
    coroutine_resume: Option<lua_CFunction>,
}

impl Tasks {
    pub fn new(limiter: Rc<Limiter>) -> Self {
        Self {
            limiter,
            schedule: Schedule::default(),
            last_error: None,
            has_open_timer: false,
            is_last_error_ignored: false,
            // Nothing can be done if nobody can read it.
            report: Rc::new(|error| drop(writeln!(io::stderr(), "{error}"))),
            shows_stack: false,
            new_child: None,
            children: Children::default(),
            parent: None,
            kept: None,
            shared_threads: None,
            native_offers: &[],
            script_arguments: &[],
            coroutine_resume: None,
        }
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
    // SAFETY: any script may call these.
    unsafe {
        vec![
            Offer::without_integers(c"spawn", SPAWN),
            Offer::without_integers(c"defer", DEFER),
            Offer::without_integers(c"resume", RESUME),
            Offer::without_integers(c"deferSelf", DEFER_SELF),
            Offer::without_integers(c"delay", DELAY),
            Offer::without_integers(c"wait", WAIT),
        ]
    }
}

// These are also what native modules get under their names. Any script may call them.
pub(crate) const SPAWN: NativeFunction = NativeFunction {
    call: spawn,
    resume: None,
};
pub(crate) const DEFER: NativeFunction = NativeFunction {
    call: defer,
    resume: None,
};
pub(crate) const DELAY: NativeFunction = NativeFunction {
    call: delay,
    resume: None,
};
pub(crate) const WAIT: NativeFunction = NativeFunction {
    call: wait,
    resume: None,
};
pub(crate) const RESUME: NativeFunction = NativeFunction {
    call: resume,
    resume: None,
};
pub(crate) const DEFER_SELF: NativeFunction = NativeFunction {
    call: defer_self,
    resume: None,
};

/// Only native modules get this one.
pub(crate) const SCRIPT_ARGUMENTS: NativeFunction = c_function(script_arguments);

fn script_arguments(state: State<'_>) -> Returned<'_> {
    // SAFETY: the call is running, in a VM with installed tasks. So its run is not over, and the arguments are still there.
    let arguments = unsafe { &*with_tasks(state.as_raw(), |tasks| tasks.script_arguments) };
    state.return_texts(arguments)
}

/// # Safety
/// `l` must be running a protected call in a VM with Luau's libraries where nothing has run, and `tasks` must live as long as the VM. From now on,
/// only `with_tasks` may use it while a script runs, and only `Vm` while it is idle.
pub(crate) unsafe fn install(l: *mut lua_State, tasks: *mut Tasks) {
    // SAFETY: as above.
    unsafe {
        lua_getfield(l, LUA_GLOBALSINDEX, c"coroutine".as_ptr());
        lua_getfield(l, -1, c"resume".as_ptr());
        (*tasks).coroutine_resume = lua_tocfunction(l, -1);
        lua_settop(l, -3);
        (*lua_callbacks(l)).userdata = tasks.cast();
    }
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
        let turn = Turn {
            coroutine,
            reference,
            resume_with: ResumeWith::Values(count),
            kept: None,
        };
        let result = add_turn(main, turn).and_then(|()| run_turns(main));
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

/// Fails, and releases its reference, if there is no memory for it.
///
/// # Safety
/// As for [`run`].
unsafe fn add_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as above.
    unsafe {
        if with_tasks(main, |tasks| tasks.schedule.reserve_turn()).is_err() {
            lua_unref(main, turn.reference);
            return Err(NO_MEMORY.into());
        }
        with_tasks(main, |tasks| tasks.schedule.add(turn));
    }
    Ok(())
}

/// Takes away all turns, so that the script ends once the running coroutine does, if there is one. Raises nothing.
///
/// # Safety
/// `l` must be running a call, or be the idle main state.
pub(crate) unsafe fn drop_turns(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        let release = |reference| {
            lua_unref(l, reference);
        };
        with_tasks(l, |tasks| mem::take(&mut tasks.schedule)).end(release);
        with_tasks(l, |tasks| tasks.limiter.clone())
            .requests
            .end(release);
    }
}

/// # Safety
/// As for [`run`].
unsafe fn run_turns(main: *mut lua_State) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        loop {
            // Also at the end, when only that is left to do.
            stop_late_requests(main)?;
            // A request that waits for another coroutine still ends, or is stopped.
            if has_nothing_to_do(main) {
                return Ok(());
            }
            check_not_stopped_by_host(main)?;
            let ready = with_tasks(main, |tasks| {
                let limiter = &tasks.limiter;
                let ends = [limiter.deadline(), limiter.requests.first_end()];
                let stop = limiter.stop().map(|stop| &**stop);
                (tasks.schedule).take_ended_waits(ends.into_iter().flatten().min(), stop)
            })
            .map_err(|error| cannot_wait(&error))?;
            let has_open_timer = ready
                .iter()
                .any(|waited| !matches!(waited.result, WaitResult::ResultOf(_)));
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
            // The time of a request can have come while the loop waited, and then none of its turns may begin.
            stop_late_requests(main)?;
            check_not_stopped_by_host(main)?;
            // Only one, because in Lute whatever has finished waiting gets its turn, and its values, before each.
            if let Some(turn) = with_tasks(main, |tasks| tasks.schedule.next()) {
                run_turn(main, turn)?;
            } else if with_tasks(main, |tasks| tasks.limiter.is_too_late()) {
                // What has its turn is stopped in it, so that the error names its line.
                return Err("the time was up while the script waited".into());
            }
        }
    }
}

/// For before the loop waits and before each turn: a stopped script waits no more, and gets no turn. Fails if so. The limiter tells the reason.
///
/// # Safety
/// As for [`with_tasks`].
unsafe fn check_not_stopped_by_host(l: *mut lua_State) -> Result<(), Error> {
    // SAFETY: as above.
    if unsafe { with_tasks(l, |tasks| tasks.limiter.is_stopped_by_host()) } {
        return Err("the script was stopped between two turns".into());
    }
    Ok(())
}

/// Also forgets each request that a script has closed, which would keep the loop waiting for nothing. With something else to do, looking for them each time would take too long.
///
/// # Safety
/// As for [`with_tasks`].
unsafe fn has_nothing_to_do(l: *mut lua_State) -> bool {
    // SAFETY: as above.
    unsafe {
        if !with_tasks(l, |tasks| tasks.schedule.is_empty()) {
            return false;
        }
        while let Some(reference) = with_tasks(l, |tasks| tasks.limiter.requests.take_closed(l)) {
            lua_unref(l, reference);
        }
        with_tasks(l, |tasks| tasks.limiter.requests.first_end().is_none())
    }
}

/// Drops what is left of each request whose time is up, and gives a turn to what its host wants to call then. Fails if there is no memory for that.
///
/// # Safety
/// As for [`run`].
unsafe fn stop_late_requests(main: *mut lua_State) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        let limiter = with_tasks(main, |tasks| tasks.limiter.clone());
        let requests = &limiter.requests;
        let late = requests.late(main);
        if late.is_empty() {
            return Ok(());
        }
        let stopped: HashSet<_> = (late.iter())
            .filter(|request| request.reason.is_some())
            .map(|request| request.number)
            .collect();
        // Taken out meanwhile, because dropping a call can run any code of Rust.
        let mut schedule = with_tasks(main, |tasks| mem::take(&mut tasks.schedule));
        // Of all at once, because this goes through all that waits.
        schedule.drop_waits(
            |coroutine| stopped.contains(&requests.number_of(coroutine)),
            |reference| {
                lua_unref(main, reference);
            },
        );
        with_tasks(main, |tasks| tasks.schedule = schedule);
        for request in late {
            let LateRequest {
                number,
                reference,
                reason,
            } = request;
            let Some(reason) = reason else {
                requests.forget(number);
                lua_unref(main, reference);
                continue;
            };
            let mut on_stopped = None;
            let result = protect(main, |l| {
                requests.close_coroutines(l, number);
                lua_rawgeti(l, LUA_REGISTRYINDEX, reference);
                let coroutine = lua_newthread(l);
                lua_rawgeti(l, 1, ON_STOPPED_IN_TABLE);
                push_text(l, reason.as_bytes());
                lua_xmove(l, coroutine, 2);
                on_stopped = Some((coroutine, lua_ref(l, 2)));
            });
            requests.forget(number);
            lua_unref(main, reference);
            result?;
            if let Some((coroutine, reference)) = on_stopped {
                let turn = Turn {
                    coroutine,
                    reference,
                    resume_with: ResumeWith::Values(1),
                    kept: None,
                };
                add_turn(main, turn)?;
            }
        }
    }
    Ok(())
}

/// Fails if a limit has stopped the script. The limiter tells the reason.
///
/// # Safety
/// As for [`with_tasks`].
unsafe fn check_not_stopped(l: *mut lua_State) -> Result<(), Error> {
    // SAFETY: as above.
    if unsafe { with_tasks(l, |tasks| tasks.limiter.was_stopped()) } {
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
        let begun = with_tasks(main, |tasks| tasks.limiter.begin_turn());
        let result = begun.and_then(|()| {
            protect(main, |l| {
                lua_rawgeti(l, LUA_REGISTRYINDEX, turn.reference);
                // A turn can take long. Once the coroutine has ended or waits, this must not be what keeps it.
                lua_unref(l, turn.reference);
                is_referenced = false;
                take_turn(l, turn.coroutine, &turn.resume_with);
            })
        });
        if is_referenced {
            // There was no memory for the protected call, or nothing can watch the time.
            lua_unref(main, turn.reference);
        }
        drop(turn.kept);
        result?;
        let last_error = with_tasks(main, |tasks| tasks.last_error.take());
        check_not_stopped(main)?;
        last_error.map_or(Ok(()), Err)
    }
}

/// # Safety
/// As for [`with_tasks`].
unsafe fn report(l: *mut lua_State, error: String) {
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
        let available_values = lua_gettop(coroutine);
        match resume_with {
            ResumeWith::Values(count) => {
                resume_with_finalizers(l, coroutine, available_values.min(*count));
            }
            ResumeWith::Error => {
                if available_values == 0 {
                    // The error is what is on top, so there must be something.
                    make_room(l, coroutine, 1);
                    lua_pushnil(coroutine);
                }
                let status = resume_within_limits(l, coroutine, RESUME_WITH_ERROR);
                settle(l, coroutine, status);
            }
        }
    }
}

/// Does something for a coroutine, such as resuming it or giving it what it has waited for. If that needs more memory than the limit, the error names the line of the coroutine.
///
/// # Safety
/// `l` must be running a call, or be the idle main state. The coroutine must be alive. `run` must raise no error.
unsafe fn within_limits<R>(l: *mut lua_State, coroutine: Coroutine, run: impl FnOnce() -> R) -> R {
    // SAFETY: as above.
    unsafe {
        let limiter = with_tasks(l, |tasks| tasks.limiter.clone());
        let before = limiter.attribute_memory_to(coroutine);
        let result = run();
        limiter.restore_memory_attribution(before);
        result
    }
}

/// Resumes a coroutine with so many arguments, or with [`RESUME_WITH_ERROR`]. Raises an error if there is no memory to tell that it cannot be resumed.
///
/// # Safety
/// `l` must be running a protected call, with the coroutine anywhere on its stack and room for a few values. The coroutine must have as many arguments on top of its stack, or its error for
/// [`RESUME_WITH_ERROR`]. It need not be suspended.
unsafe fn resume_within_limits(l: *mut lua_State, coroutine: Coroutine, arguments: c_int) -> c_int {
    // SAFETY: as above.
    unsafe {
        let status = within_limits(l, coroutine, || resume_other(coroutine, l, arguments));
        if status == RESUME_WITHOUT_MEMORY {
            raise_text(l, NO_MEMORY.as_bytes());
        }
        status
    }
}

/// Resumes a coroutine until it waits or ends, and then runs what it left for its end.
///
/// # Safety
/// `l` must be running a protected call, with the coroutine on top of its stack and room for a few values. The coroutine must have as many arguments on its stack. It need not be suspended: then Luau
/// does not run it, and the error is that it cannot be resumed.
pub(crate) unsafe fn resume_with_finalizers(
    l: *mut lua_State,
    coroutine: Coroutine,
    arguments: c_int,
) {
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
/// coroutine must also be on the stack of `l`, which must have room for a few values. If a script has added some meanwhile, with `task.defer` on the coroutine that is `l`, they are above it.
unsafe fn settle(l: *mut lua_State, mut coroutine: Coroutine, mut status: c_int) {
    // SAFETY: as above. Each round leaves as much on `l` as there was.
    unsafe {
        // Where each finalizer goes, so that they do not pile up.
        let mut finalizer_index = None;
        // Only what the loop itself has resumed is the last thing to do.
        let is_turn = lua_mainthread(l) == l;
        while status != LUA_YIELD && status != LUA_BREAK {
            // Not so if it could not be resumed at all, such as with too many inside each other.
            let has_ended = status == LUA_OK || lua_costatus(l, coroutine) == LUA_COERR;
            let has_finalizers = has_ended && lua_hasfinalizers(coroutine) != 0;
            let error = (status != LUA_OK)
                .then(|| text_of_failure(l, coroutine))
                .flatten();
            if !has_finalizers {
                if let Some(error) = error {
                    record_failure(l, is_turn, error);
                }
                // As in Lute, its results or its error stay on its stack.
                break;
            }
            let arguments;
            (coroutine, arguments) = make_finalizer(l, coroutine);
            match finalizer_index {
                Some(index) => lua_replace(l, index),
                None => finalizer_index = Some(lua_gettop(l)),
            }
            // Before the finalizers run, because they may never finish.
            if let Some(error) = error {
                record_failure(l, false, error);
            }
            status = resume_within_limits(l, coroutine, arguments);
        }
        if let Some(index) = finalizer_index {
            // What a script has added meanwhile stays.
            lua_remove(l, index);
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
        with_tasks(l, |tasks| {
            tasks.limiter.requests.share(coroutine, finalizer)
        });
        (finalizer, move_finalizers(l, coroutine, finalizer))
    }
}

/// How the error shows itself that is on top of the stack of a coroutine that has failed. As in Lute, only texts and numbers do, and the errors of Rust functions, which are texts there.
/// Nothing if its request was stopped: `on_stopped` of [`request_functions`](crate::request_functions) tells that.
///
/// # Safety
/// `l` must be running a call, with room for a few values. The coroutine must be alive.
unsafe fn text_of_failure(l: *mut lua_State, coroutine: Coroutine) -> Option<String> {
    // SAFETY: as above.
    unsafe {
        match with_tasks(l, |tasks| tasks.limiter.requests.why_stopped(coroutine)) {
            Some(Stopped::Request) => return None,
            Some(Stopped::Background(reason)) => return Some(reason),
            None => {}
        }
        lua_xpush(coroutine, l, -1);
        let mut text = text_of_error(l, lua_gettop(l)).unwrap_or_default();
        lua_settop(l, -2);
        if with_tasks(l, |tasks| tasks.shows_stack) {
            let stack = [b"\nstacktrace:\n", &*stack_lines(coroutine)].concat();
            if text.try_reserve_exact(stack.len()).is_err() {
                text = NO_MEMORY.into();
            }
            text.extend(stack);
        }
        Some(into_string(text))
    }
}

/// What is no text in it is replaced. If there is no memory for that, so is all of it.
fn into_string(text: Vec<u8>) -> String {
    /// In UTF-8, of what takes the place of a wrong byte.
    const REPLACEMENT_SIZE: usize = char::REPLACEMENT_CHARACTER.len_utf8();

    String::from_utf8(text).unwrap_or_else(|error| {
        let mut replaced = String::new();
        let most_bytes = error.as_bytes().len().saturating_mul(REPLACEMENT_SIZE);
        if replaced.try_reserve(most_bytes).is_err() {
            return NO_MEMORY.to_owned();
        }
        for chunk in error.as_bytes().utf8_chunks() {
            replaced += chunk.valid();
            if !chunk.invalid().is_empty() {
                replaced.push(char::REPLACEMENT_CHARACTER);
            }
        }
        replaced
    })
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
        if can_be_result && has_nothing_to_do(l) {
            with_tasks(l, |tasks| {
                tasks.last_error = Some(error);
                tasks.is_last_error_ignored = tasks.has_open_timer;
            });
        } else {
            report(l, error);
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

pub(crate) unsafe extern "C-unwind" fn spawn(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let expected = "task.spawn: Expected a thread or function as the first argument.";
        resume_now(l, give_arguments(l, 1, expected, IfRunning::Copy))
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
        resume_now(l, give_arguments(l, 1, expected, IfRunning::Copy))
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
            raise(l, format_args!("cannot resume thread with status {status}"));
        }
        resume_with_finalizers(l, coroutine, arguments);
    }
    1
}

unsafe extern "C-unwind" fn defer(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let expected = "task.defer: Expected a thread or function as the first argument.";
        reserve(l, Schedule::reserve_turn);
        let prepared = give_arguments(l, 1, expected, IfRunning::Copy);
        let turn = Turn {
            coroutine: prepared.coroutine,
            reference: lua_ref(l, prepared.place),
            resume_with: ResumeWith::Values(prepared.arguments),
            kept: None,
        };
        with_tasks(l, |tasks| tasks.schedule.add(turn));
    }
    1
}

/// Raises an error if there is no memory for one more of what the function of [`Schedule`] makes room for.
///
/// # Safety
/// `l` must be running a call.
unsafe fn reserve(
    l: *mut lua_State,
    make_room: impl FnOnce(&mut Schedule) -> Result<(), TryReserveError>,
) {
    // SAFETY: as above.
    unsafe {
        if with_tasks(l, |tasks| make_room(&mut tasks.schedule)).is_err() {
            raise(l, NO_MEMORY);
        }
    }
}

unsafe extern "C-unwind" fn defer_self(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        if lua_gettop(l) != 0 {
            raise(l, "task.deferSelf does not take any arguments");
        }
        reserve(l, Schedule::reserve_turn);
        let turn = Turn {
            coroutine: l,
            reference: reference_to_running(l),
            resume_with: ResumeWith::Values(0),
            kept: None,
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
            raise(
                l,
                format_args!("invalid type {name} passed into task.delay"),
            );
        };
        let duration = clamped_duration(seconds);
        // Lute's words, which name the wrong function.
        let expected = "can only pass threads or functions to task.spawn";
        reserve(l, Schedule::reserve_timer);
        let prepared = give_arguments(l, 2, expected, IfRunning::Keep);
        let waited = EndedWait {
            coroutine: prepared.coroutine,
            reference: lua_ref(l, prepared.place),
            result: WaitResult::Values(prepared.arguments),
        };
        with_tasks(l, |tasks| {
            tasks
                .schedule
                .add_at(tasks.schedule.now() + duration, waited);
        });
        // Unlike Lute, which returns what is below its stack here. Its type definitions say that this is the coroutine.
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
        reserve(l, Schedule::reserve_timer);
        let now = with_tasks(l, |tasks| tasks.schedule.now());
        let waited = EndedWait {
            coroutine: l,
            reference: reference_to_running(l),
            result: WaitResult::SecondsSince(now),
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

/// Whether the coroutine waits for another one that it has resumed with Luau's `coroutine.resume`.
///
/// # Safety
/// `l` must be running a call. The coroutine must be alive.
unsafe fn is_in_coroutine_resume(l: *mut lua_State, coroutine: Coroutine) -> bool {
    // SAFETY: as above.
    unsafe {
        if lua_costatus(l, coroutine) != LUA_CONOR {
            return false;
        }
        // For the function that is looked at. The one that runs may have filled all of its room.
        make_room_on_other(l, coroutine, 1);
        running_c_function(coroutine)
            .zip(with_tasks(l, |tasks| tasks.coroutine_resume))
            .is_some_and(|(running, resume)| ptr::fn_addr_eq(running, resume))
    }
}

/// What to do with arguments for the coroutine that runs. They are on its stack already.
#[derive(PartialEq)]
enum IfRunning {
    /// Puts them on top again.
    Copy,
    /// Leaves them where they are. For `delay`, which drops them when it returns, so that copies would only take room.
    Keep,
}

/// What [`give_arguments`] has made ready.
struct Prepared {
    coroutine: Coroutine,
    /// How many it was given. They are on top of its stack, unless it is in `coroutine.resume`, which would drop them, or [`IfRunning::Keep`] has left them where they were.
    arguments: c_int,
    /// Where the coroutine is on the stack of the call.
    place: c_int,
}

/// Puts what is behind this argument on the stack of the coroutine that the argument is, or of a new one for a function. Raises `expected` if it is something else.
///
/// The steps are those of Lute. The coroutine can be the running one. With [`IfRunning::Copy`], the arguments are on top of its own stack then, and `defer` returns the last of them, as in Lute.
///
/// # Safety
/// `l` must be running a call.
unsafe fn give_arguments(
    l: *mut lua_State,
    argument: c_int,
    expected: &str,
    if_running: IfRunning,
) -> Prepared {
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
        // What is below stays as in Lute, where it counts for how many values another coroutine can give to this one meanwhile.
        let place = lua_gettop(l);
        // `coroutine.resume` would drop them anyway, but expects its own values at fixed places when it runs what the coroutine that it has resumed left for its end.
        // In Lute they count towards the 8,000 values that its stack may have, so several turns together can be refused there and are not here.
        let stays = coroutine == l && if_running == IfRunning::Keep;
        if !stays && !is_in_coroutine_resume(l, coroutine) {
            let count = place - first;
            make_room(l, coroutine, count);
            // One that has not stopped is in a C function, which counts on room for a few values of its own. That is not part of what a script may have.
            if matches!(lua_costatus(l, coroutine), LUA_CORUN | LUA_CONOR) {
                make_room_on_other(l, coroutine, count + LUA_MINSTACK);
            }
            for index in first..place {
                lua_xpush(l, coroutine, index);
            }
        }
        Prepared {
            coroutine,
            arguments,
            place,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
