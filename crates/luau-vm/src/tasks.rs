//! Tasks: Luau coroutines that wait without holding each other up. [`run`] runs a script with all of its tasks. The only loop is in
//! [`run_turns`], which resumes them one after the other.
//!
//! An error may only be raised on the state that is running a call. So whatever can raise one, such as making a table,
//! happens there, and values are then moved to the coroutine, which never raises.

use std::{
    ffi::{CStr, c_int},
    io::{self, Write},
    mem,
    ptr::{self, NonNull},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use luau_sys::*;

use crate::{
    copied::Failure,
    limits::Limiter,
    run_end::{MUST_END, is_end_noticed, raise_if_over},
    schedule::{Anchor, Call, Coroutine, Finish, Schedule, Turn},
    scope::{Reason, RunEnd, Scope, WorkerLimits},
    state::{NativeFunction, abort_on_panic, finish_call, is_shown_by_foreign_function, push_failure_value, raise, text_at},
    vm::{Error, Offer, protect},
    worker::{NewVm, Serving},
};

mod coroutine;

pub(crate) struct Tasks {
    pub limiter: Rc<Limiter>,
    schedule: Schedule,
    /// What the coroutine that is about to go on was waiting for.
    finish: Option<Finish>,
    phase: Phase,
    /// Of the run that there is, or was last. See [`Self::end`].
    pub run: Option<RunEnd>,
    /// Of this VM. That of a worker has the one of its script.
    pub scope: Arc<Scope>,
    /// Tells of an error that a coroutine other than the script did not catch, when it happens.
    pub report: Rc<dyn Fn(&str)>,
    /// Scripts have numbers for times, counted from here.
    start: Instant,
    /// Makes the VM of each worker, if there can be any.
    pub new_vm_of_worker: Option<NewVm>,
    /// If the script is a worker itself.
    pub serving: Option<Rc<Serving>>,
}

/// How far the script is. While it runs, it only goes from one to the next. Then `release_all` sets it back.
#[derive(Default)]
enum Phase {
    /// None runs.
    #[default]
    Idle,
    /// This is its main coroutine, which has not ended.
    Running(Coroutine),
    /// Its main coroutine has ended, or a limit has stopped the script. What was left for its end can still run.
    CleaningUp(Cleanup),
}

#[derive(Default)]
struct Cleanup {
    /// What runs that, which is a part of the script too.
    finalizer: Option<Finalizer>,
    /// A reference to the error that ended the script. The first one stays, whatever goes wrong here.
    error: Option<c_int>,
}

struct Finalizer {
    coroutine: Coroutine,
    /// Keeps it alive.
    reference: c_int,
}

impl Phase {
    /// The coroutine that is the script now.
    fn script(&self) -> Option<Coroutine> {
        match self {
            Self::Idle => None,
            Self::Running(coroutine) => Some(*coroutine),
            Self::CleaningUp(cleanup) => cleanup.finalizer.as_ref().map(|one| one.coroutine),
        }
    }

    fn error(&self) -> Option<c_int> {
        match self {
            Self::CleaningUp(cleanup) => cleanup.error,
            Self::Idle | Self::Running(_) => None,
        }
    }

    /// Goes on to the cleanup, if it is not there yet, and changes something about that.
    fn enter_cleanup<R>(&mut self, change: impl FnOnce(&mut Cleanup) -> R) -> R {
        let mut cleanup = match mem::take(self) {
            Self::CleaningUp(cleanup) => cleanup,
            Self::Idle | Self::Running(_) => Cleanup::default(),
        };
        let result = change(&mut cleanup);
        *self = Self::CleaningUp(cleanup);
        result
    }
}

impl Tasks {
    pub fn new(limiter: Rc<Limiter>) -> Self {
        Self {
            limiter,
            schedule: Schedule::default(),
            finish: None,
            phase: Phase::Idle,
            run: None,
            scope: Scope::new(WorkerLimits::default()),
            // If nobody can read it, the result of the script still says that there was one.
            report: Rc::new(|error| drop(writeln!(io::stderr(), "{error}"))),
            start: Instant::now(),
            new_vm_of_worker: None,
            serving: None,
        }
    }

    /// Of the run that there is, or was last.
    pub fn end(&self) -> &RunEnd {
        self.run.as_ref().expect("only a script asks for this")
    }

    /// The error of a worker, if the script has got one for that. Whatever went wrong in the script since then came of it.
    fn failure_behind_error(&self) -> Option<Arc<Failure>> {
        let failure = self.end().worker_failure();
        failure
            .filter(|_| self.serving.is_none() && self.end().has_told_script())
            .cloned()
    }

    /// The error of a worker, if the script has got one for that, or else this one. See [`Self::failure_behind_error`].
    fn worker_failure_or(&self, error: Error) -> Error {
        let failure = self.failure_behind_error();
        failure.map_or(error, |failure| failure.to_string())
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
/// `coroutine.resume` leaves one from `defer` or `delay` as it is, so the coroutine is resumed again then, unless it has ended or waits by then.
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
            let anchor = anchor_with_arguments(l, 1);
            with_tasks(l, |tasks| {
                tasks.schedule.add(script, anchor);
                tasks.phase = Phase::Running(script);
            });
        })
        .and_then(|()| run_turns(main));
        let result = result.and_then(|()| {
            if let Some(script) = with_tasks(main, |tasks| tasks.phase.script())
                && lua_costatus(main, script) == LUA_COSUS
            {
                return Err("the script waits for something that never happens".into());
            }
            Ok(())
        });
        let result = end_run(main, result);
        release_all(main);
        result
    }
}

/// Ends the run of a script that has nothing left to do and ended with this result, and returns the result of all.
///
/// Of several errors the first of these counts: that of a limit, that of the script, that of a worker, and that a task has failed. That of the
/// script only counts if it did not come of a worker's: see [`record_failure`]. No worker may have interrupted what shows it either: see
/// [`end_with_error`].
///
/// # Safety
/// As for [`run`].
unsafe fn end_run(main: *mut lua_State, result: Result<(), Error>) -> Result<(), Error> {
    // SAFETY: as above.
    unsafe {
        let (end, limiter) = with_tasks(main, |tasks| (tasks.end().clone(), tasks.limiter.clone()));
        let (serving, scope) =
            with_tasks(main, |tasks| (tasks.serving.clone(), tasks.scope.clone()));
        // If the time is up, that is the reason.
        end.end_if_past_deadline();
        // The workers have nobody left to work for, whatever the result is.
        end.end_for(Reason::Finished);
        let result = if serving.is_some() {
            // What the worker has started is for the script to wait for and to tell.
            result
        } else {
            scope.wait_for_workers_below(&end);
            let result = result.and_then(|()| end.result());
            // The last function that it called can have ended it, so that nothing was left to stop.
            let was_stopped = end.reason() == Some(Reason::Stopped);
            if was_stopped && result.is_ok() {
                Err(MUST_END.into())
            } else {
                result
            }
        };
        limiter.end_script(&end);
        let result = limiter.limit_error_or(result);
        if let (Some(serving), Err(error)) = (serving, &result) {
            serving.fail(error);
        }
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
        let (phase, anchors) = with_tasks(main, |tasks| {
            tasks.finish = None;
            let phase = mem::take(&mut tasks.phase);
            (phase, tasks.schedule.end())
        });
        for anchor in anchors {
            release(main, anchor);
        }
        if let Phase::CleaningUp(Cleanup { finalizer, error }) = phase {
            let finalizer = finalizer.map(|finalizer| finalizer.reference);
            for reference in finalizer.into_iter().chain(error) {
                lua_unref(main, reference);
            }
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
            let end_of_round = with_tasks(main, |tasks| {
                let end = tasks.run.as_ref().expect("it runs");
                tasks.schedule.wait_for_turns(end)?;
                Ok(tasks.schedule.end_of_round())
            })
            .map_err(|error| cannot_wait(&error))?;
            // What has its turn is stopped in it, so that the error of a limit names its line. `accept` also notes that the script hears of the end, for
            // `worker_failure_or`.
            if end_of_round.is_none() && with_tasks(main, |tasks| tasks.end().accept(()).is_none()) {
                return Err(with_tasks(main, |tasks| {
                    tasks.worker_failure_or(MUST_END.into())
                }));
            }
            while let Some(turn) = with_tasks(main, |tasks| tasks.schedule.next(end_of_round)) {
                run_turn(main, turn)?;
            }
        }
    }
}

/// Fails if there is no memory for it, if the script did not catch an error, or if a limit has stopped it.
///
/// # Safety
/// As for [`run`].
unsafe fn run_turn(main: *mut lua_State, turn: Turn) -> Result<(), Error> {
    // SAFETY: as for `run`.
    unsafe {
        let result = protect_turn(main, turn);
        // Also if the end came before what the script has left for its own.
        if let Some(error) = with_tasks(main, |tasks| tasks.phase.error()) {
            return Err(end_with_error(main, error));
        }
        result.map_err(|error| with_tasks(main, |tasks| tasks.worker_failure_or(error)))?;
        // Such as while the text of an error was made. The limiter tells the reason.
        if with_tasks(main, |tasks| tasks.limiter.was_stopped()) {
            return Err("the script was stopped".into());
        }
        Ok(())
    }
}

/// The end of the cleanup of a script that failed with the error of this reference. Returns how that shows itself, or why it cannot. A worker that
/// fails can still interrupt what the script does to show it.
///
/// # Safety
/// As for [`run`].
unsafe fn end_with_error(main: *mut lua_State, error: c_int) -> Error {
    // SAFETY: as for `run`.
    unsafe {
        let mut shown = (String::new(), None);
        // Only what happens from here on is a reason not to have the text.
        with_tasks(main, |tasks| tasks.end().forget_told_script());
        let result = protect(main, |l| {
            lua_rawgeti(l, LUA_REGISTRYINDEX, error);
            let finalizer = push_text_of_error(l);
            shown = (text_at(l, -1), finalizer);
        });
        let (text, finalizer) = shown;
        let error = result.err().unwrap_or(text);
        let error = with_tasks(main, |tasks| tasks.worker_failure_or(error));
        if let Some(turn) = finalizer {
            // As for the script itself: until it waits. Nothing else gets another turn, not even what an error of this leaves in the same way.
            // The error of the script is the one to tell of.
            let _ = protect_turn(main, turn);
        }
        error
    }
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

/// Has a coroutine go on. All that Rust resumes of a script goes through here, except for what shows an error. Once the run is over, this raises an
/// error on `l` instead.
///
/// # Safety
/// As for [`resume_within_limits`].
unsafe fn resume_unless_over(l: *mut lua_State, coroutine: Coroutine, arguments: c_int) -> c_int {
    // SAFETY: as above.
    unsafe {
        // Memory can have been refused where nothing of Luau has raised the error for it yet.
        end_if_memory_was_refused(l);
        raise_if_over(l, coroutine);
        resume_within_limits(l, coroutine, arguments)
    }
}

/// Ends the run if Luau was refused memory that a script had asked for. So call this where Luau runs a function or is about to, and not
/// in a collection. The host, or who works with this worker, hears of it here, before anything of the script can run again.
///
/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks that runs a script.
pub(crate) unsafe fn end_if_memory_was_refused(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        let refused = with_tasks(l, |tasks| {
            tasks.limiter.was_stopped().then(|| {
                tasks.end().end_for(Reason::Limit);
                (tasks.limiter.clone(), tasks.serving.clone())
            })
        });
        if let Some((limiter, Some(serving))) = refused
            && let Err(error) = limiter.limit_error_or(Ok(()))
        {
            serving.fail(&error);
        }
    }
}

/// Resumes a coroutine until it waits or ends, and then runs what it left for its end.
///
/// # Safety
/// As for [`resume_within_limits`]. The coroutine must also be suspended, and on top of the stack of `l`, which must have room for a few values.
unsafe fn resume_with_finalizers(l: *mut lua_State, coroutine: Coroutine, arguments: c_int) {
    // SAFETY: as above.
    unsafe {
        let status = resume_unless_over(l, coroutine, arguments);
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
        let is_script = is_script(l, coroutine);
        // An error, while there is one, is above it.
        let coroutine_index = lua_gettop(l);
        while status != LUA_YIELD && status != LUA_BREAK {
            // Not so if it could not be resumed at all, such as with too many inside each other.
            let has_ended = status == LUA_OK || lua_costatus(l, coroutine) == LUA_COERR;
            if has_ended {
                retire(l, coroutine);
            }
            let has_finalizers = has_ended && lua_hasfinalizers(coroutine) != 0;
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
                if is_script {
                    keep_as_script(l, coroutine);
                }
                lua_replace(l, coroutine_index);
            }
            if status != LUA_OK {
                // Only now, because telling of it can run a part of the script. And not later, because the finalizers may never finish.
                record_failure(l, is_script);
                lua_settop(l, -2);
            }
            if !has_finalizers {
                if status == LUA_OK {
                    // With its results on the stack, it would count as suspended.
                    lua_settop(coroutine, 0);
                }
                return;
            }
            status = resume_unless_over(l, coroutine, arguments);
        }
        if status == LUA_YIELD {
            // Nobody wants what it yields. What a function left there while it waits is below that.
            lua_settop(coroutine, 0);
        }
    }
}

/// `coroutine.resume` for the script itself, so that this ends as it does when the loop resumes it. The only difference is that a copy of what it
/// yields or returns, or of its error, goes to who called this. That does not wait for what the script has left for its end.
///
/// # Safety
/// `l` must be running a call, with the coroutine as its first value and the arguments behind it. That must be the script, and suspended.
unsafe fn resume_script(l: *mut lua_State, script: Coroutine) -> c_int {
    // SAFETY: as above.
    unsafe {
        let arguments = lua_gettop(l) - 1;
        move_arguments(l, script, arguments);
        let status = resume_unless_over(l, script, arguments);
        let has_failed = status != LUA_OK && status != LUA_YIELD && status != LUA_BREAK;
        let count = if has_failed { 1 } else { lua_gettop(script) };
        let has_room = lua_checkstack(l, count + LUA_MINSTACK) != 0;
        if has_room {
            lua_pushboolean(l, c_int::from(!has_failed));
            for index in 1..=count {
                lua_xpush(script, l, if has_failed { -1 } else { index });
            }
        }
        lua_pushvalue(l, 1);
        settle(l, script, status);
        lua_settop(l, -2);
        if !has_room {
            raise(l, "too many results to resume");
        }
        1 + count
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

/// # Safety
/// `l` must belong to a VM with [`install`]ed tasks.
unsafe fn is_script(l: *mut lua_State, coroutine: Coroutine) -> bool {
    // SAFETY: as above.
    unsafe { with_tasks(l, |tasks| tasks.phase.script() == Some(coroutine)) }
}

/// What the script has left for its end is a part of it.
///
/// # Safety
/// `l` must be running a protected call, with this coroutine on top of its stack. The one that was the script until now must be [`retire`]d.
unsafe fn keep_as_script(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        let reference = lua_ref(l, -1);
        let finalizer = Finalizer {
            coroutine,
            reference,
        };
        with_tasks(l, |tasks| {
            tasks
                .phase
                .enter_cleanup(|cleanup| cleanup.finalizer = Some(finalizer))
        });
    }
}

/// For the error on top of the stack, which a coroutine did not catch: that of the script ends it, and any other is reported.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
unsafe fn record_failure(l: *mut lua_State, is_script: bool) {
    // SAFETY: as above.
    unsafe {
        let (is_over, reason) = with_tasks(l, |tasks| {
            let reason = tasks.failure_behind_error();
            // Nobody wants to hear of what goes wrong in a worker after its end.
            let is_over = tasks.end().has_told_script()
                || tasks.serving.is_some() && tasks.end().is_over()
                || tasks.limiter.was_stopped();
            (is_over, reason)
        });
        // What stops all can come up in any coroutine.
        if is_script || is_over {
            if with_tasks(l, |tasks| tasks.phase.error().is_none()) {
                if let Some(failure) = reason {
                    push_failure_value(l, &failure);
                    lua_replace(l, -2);
                }
                let error = lua_ref(l, -1);
                with_tasks(l, |tasks| {
                    tasks
                        .phase
                        .enter_cleanup(|cleanup| cleanup.error = Some(error))
                });
            }
        } else {
            let report = with_tasks(l, |tasks| {
                match &tasks.serving {
                    Some(serving) => serving.task_failed(),
                    None => tasks.end().task_failed(),
                }
                tasks.report.clone()
            });
            push_text_and_schedule_finalizer(l);
            let text = text_at(l, -1);
            lua_settop(l, -2);
            abort_on_panic(|| report(&text));
        }
    }
}

/// [`push_text_of_error`] for an error that does not end the script. What that leaves for its end runs in a task of its own. If it ran at once, an
/// error of it that leaves something again when it is shown, and so on, would fill the stack of the thread.
///
/// # Safety
/// As for [`push_text_of_error`].
pub(crate) unsafe fn push_text_and_schedule_finalizer(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        if let Some(turn) = push_text_of_error(l) {
            with_tasks(l, |tasks| tasks.schedule.add(turn.coroutine, turn.anchor));
        }
    }
}

/// Pushes how the error on top of the stack shows itself, which need not be UTF-8. A script can have a part in that, which runs in a coroutine of its
/// own. Returns the turn that runs what that part has left for its end.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
unsafe fn push_text_of_error(l: *mut lua_State) -> Option<Turn> {
    const CANNOT_BE_SHOWN: &CStr = c"an error that cannot be shown";

    unsafe extern "C-unwind" fn show(l: *mut lua_State) -> c_int {
        // SAFETY: called by Luau, with the error.
        unsafe { luaL_tolstring(l, 1, ptr::null_mut()) };
        1
    }
    // SAFETY: as above. The stack keeps the new state alive, which has room for a few values.
    unsafe {
        if is_end_noticed(l) && is_shown_by_foreign_function(l) {
            lua_pushstring(l, CANNOT_BE_SHOWN.as_ptr());
            lua_insert(l, -2);
            lua_settop(l, -2);
            return None;
        }
        let formatter = lua_newthread(l);
        lua_pushcclosurek(l, Some(show), c"show".as_ptr(), 0, None);
        lua_pushvalue(l, -3);
        lua_xmove(l, formatter, 2);
        // Unlike a protected call, this counts on from `l`: what shows an error can fail with an error that shows itself, and so on. It
        // cannot wait, because `luaL_tolstring` calls the script. If it fails, there is the error of that instead, which need not be a text.
        resume_within_limits(l, formatter, 1);
        if lua_type(formatter, -1) == LUA_TSTRING {
            lua_xpush(formatter, l, -1);
        } else {
            lua_pushstring(l, CANNOT_BE_SHOWN.as_ptr());
        }
        // Below its text, which nothing needs from there.
        lua_insert(l, -2);
        retire(l, formatter);
        let finalizer =
            (lua_hasfinalizers(formatter) != 0).then(|| prepare_finalizers(l, formatter));
        lua_settop(formatter, 0);
        lua_settop(l, -2);
        finalizer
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
pub(crate) unsafe extern "C-unwind" fn finish_wait_for_call(
    l: *mut lua_State,
    _: c_int,
) -> c_int {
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
        let duration = clamped_duration(luaL_checknumber(l, 1));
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
        let duration = clamped_duration(if lua_type(l, 1) == LUA_TNUMBER {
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

/// 30 years is as good as for ever, and still a time that every system has.
fn clamped_duration(seconds: f64) -> Duration {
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

/// Anchors the function or coroutine that is this argument, with those behind it as its own. Leaves the coroutine on top.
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
        check_can_schedule(l, coroutine);
        (coroutine, anchor_with_arguments(l, argument))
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
        if with_tasks(l, |tasks| tasks.schedule.contains(coroutine)) {
            raise(l, "this coroutine is already waiting or deferred");
        }
        if has_ended(l, coroutine) {
            raise(l, "cannot resume dead coroutine");
        }
    }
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
/// away, and drops the call that it waits for, before Luau touches its stack. If it runs a call of a worker, the caller hears of it, before anything
/// that the coroutine has left for its end can fail. If it is the script, that goes on to its cleanup. `Tasks` has the only
/// copy of all that and gives it away, so nothing is released twice, and a call or time that comes later finds nobody. Raises nothing.
///
/// # Safety
/// As for [`unschedule`]. Something other than `Tasks` must keep the coroutine alive, and nothing may go on with it.
pub(crate) unsafe fn retire(l: *mut lua_State, coroutine: Coroutine) {
    // SAFETY: as above.
    unsafe {
        unschedule(l, coroutine);
        set_waiting(coroutine, false);
        if let Some(serving) = with_tasks(l, |tasks| tasks.serving.clone()) {
            // Then that is what the caller of a worker has to hear.
            end_if_memory_was_refused(l);
            serving.coroutine_ended(coroutine);
        }
        if is_script(l, coroutine) {
            let finalizer = with_tasks(l, |tasks| {
                tasks
                    .phase
                    .enter_cleanup(|cleanup| cleanup.finalizer.take())
            });
            if let Some(finalizer) = finalizer {
                lua_unref(l, finalizer.reference);
            }
        }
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
            luaL_checkstack(l, 1, c"arguments".as_ptr());
            lua_createtable(l, arguments + 1, 0);
            lua_insert(l, index);
            for place in (1..=arguments + 1).rev() {
                lua_rawseti(l, index, place);
            }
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
