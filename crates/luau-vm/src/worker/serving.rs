//! The worker's side of its calls.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    ffi::{CStr, c_int, c_void},
    mem,
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};

use luau_sys::*;
use tokio::{sync::oneshot, time::timeout};

use super::{
    NewVm, copy_budget,
    message::{Reply, Request, Start},
    queue::{Queue, Taken},
    read,
};
use crate::{
    budget::Budget,
    copied::{Copied, Failure},
    limits::collect,
    run_end::MUST_END,
    schedule::{Coroutine, Finish},
    scope::{Reason, RunEnd, Scope},
    state::{NativeFunction, abort_on_panic, set_function},
    tags,
    tasks::{
        end_if_memory_was_refused, finish_wait_for_call, push_text_and_schedule_finalizer, spawn, wait_for_call, with_tasks,
    },
    vm::Error,
};

/// What a worker has of its calls.
pub(crate) struct Serving {
    queue: Arc<Queue<Request>>,
    phase: RefCell<Phase>,
    end: RunEnd,
    copy_budget: Arc<Budget>,
    /// Has a clone in each call without an answer.
    open_calls: Rc<()>,
    /// The calls that have begun, by the coroutine that runs each. It may be gone without a word if nothing goes on with it.
    running: RefCell<BTreeMap<Coroutine, Weak<PendingCall>>>,
    /// The call that is out of the queue and not yet with `worker.luau`. If there is no memory for that, it stays here until the worker has ended,
    /// so that its caller can find out why.
    next_call: RefCell<Option<Rc<PendingCall>>>,
}

/// How far a worker is. It only goes from one to a later one.
enum Phase {
    /// Whoever starts it waits for this.
    Loading {
        /// For the names of the functions.
        ready: oneshot::Sender<Reply>,
        /// Whether a task has failed that the script does not know of yet.
        has_failed_task: bool,
    },
    /// It takes calls.
    Ready,
    /// It could not start, or has failed. The script knows why, and nothing that goes wrong from then on is a matter of it.
    Failed,
}

/// How long a worker is idle before it looks for forgotten calls. This doubles each time, so that calls that take long cost little.
const FIRST_COLLECTION: Duration = Duration::from_secs(1);
const LONGEST_BETWEEN_COLLECTIONS: Duration = Duration::from_secs(60);

impl Drop for Serving {
    fn drop(&mut self) {
        self.queue.close_and_clear();
    }
}

impl Serving {
    pub(super) fn new(
        queue: Arc<Queue<Request>>,
        ready: oneshot::Sender<Reply>,
        end: RunEnd,
        copy_budget: Arc<Budget>,
    ) -> Self {
        Self {
            queue,
            phase: RefCell::new(Phase::Loading {
                ready,
                has_failed_task: false,
            }),
            end,
            copy_budget,
            open_calls: Rc::default(),
            running: RefCell::default(),
            next_call: RefCell::default(),
        }
    }

    /// Tells whoever starts this that it takes calls from here on.
    fn is_ready(&self, names: Copied) {
        let mut phase = self.phase.borrow_mut();
        if let Phase::Loading { .. } = *phase
            && let Phase::Loading {
                ready,
                has_failed_task,
            } = mem::replace(&mut *phase, Phase::Ready)
        {
            drop(phase);
            if has_failed_task {
                self.end.task_failed();
            }
            // It fails if the script had to end while it waited for this.
            let _ = ready.send(Ok(names));
        }
    }

    /// Ends a worker that cannot go on, and tells why, once. For one that is loading, that is an error of `create`, whatever its module has begun. Otherwise the
    /// script ends too, and has failed. One that was told to end has not failed.
    fn fail_with(&self, failure: Failure) {
        match self.phase.replace(Phase::Failed) {
            Phase::Loading { ready, .. } => {
                self.end.end_for(Reason::Stopped);
                let _ = ready.send(Err(failure));
            }
            Phase::Ready if self.end.reason() != Some(Reason::Stopped) => {
                self.end.worker_failed(failure.into());
            }
            Phase::Ready | Phase::Failed => {}
        }
    }

    /// As [`Self::fail_with`], for an error of its VM.
    pub fn fail(&self, error: &Error) {
        self.fail_with(match Failure::of_text(error, &self.copy_budget) {
            // It is too late to wait for calls, as that would say.
            Failure::Full(_) => {
                Failure::Fixed("a worker has failed, and there is no room to say why")
            }
            failure => failure,
        });
    }

    /// For an error that a task of the worker did not catch. If the worker cannot start, only the error of `create` counts.
    pub fn task_failed(&self) {
        match &mut *self.phase.borrow_mut() {
            Phase::Loading {
                has_failed_task, ..
            } => *has_failed_task = true,
            Phase::Ready => self.end.task_failed(),
            Phase::Failed => {}
        }
    }

    /// Notes which coroutine runs this call.
    fn begin(&self, coroutine: Coroutine, call: &Rc<PendingCall>) {
        let mut running = self.running.borrow_mut();
        // Forgotten ones leave theirs behind. Looking only this often costs little for each call.
        if running.len() > 2 * Rc::strong_count(&self.open_calls) {
            running.retain(|_, call| call.strong_count() > 0);
        }
        running.insert(coroutine, Rc::downgrade(call));
    }

    /// Tells the caller if this one ran a call that has no answer yet.
    pub fn coroutine_ended(&self, coroutine: Coroutine) {
        let call = self.running.borrow_mut().remove(&coroutine);
        if let Some(call) = call.and_then(|call| call.upgrade()) {
            answer_call(&call, Err(Failure::Fixed("the call was cancelled")));
        }
    }

    /// Waits for a call, or until nobody can call any more. Returns `false` if it is time to look for calls that nothing goes on with. Luau only does
    /// so when a script makes something, and an idle worker makes nothing.
    async fn wait_for_call(&self, until_collection: Duration) -> bool {
        let call = self.queue.wait();
        if Rc::strong_count(&self.open_calls) > 1 {
            return timeout(until_collection, call).await.is_ok();
        }
        call.await;
        true
    }
}

/// Gives a caller its answer, if it has none.
fn answer_call(call: &PendingCall, result: Reply) {
    if let Some(call) = call.take() {
        // It fails if the caller was cancelled, or its script has ended. Then this drops the copies.
        let _ = call.reply.send(result);
    }
}

/// A call of the worker. `worker.luau` holds an [`Rc`] of it. It can be answered once. The caller hears of it when Luau has collected this
/// without an answer. Scripts cannot make one, or get at that of another call.
type PendingCall = Cell<Option<OpenCall>>;

struct OpenCall {
    reply: oneshot::Sender<Reply>,
    /// Counts it in [`Serving::open_calls`].
    _open: Rc<()>,
}

unsafe extern "C-unwind" fn drop_pending_call(_: *mut lua_State, call: *mut c_void) {
    // SAFETY: Luau calls this once, for what `push_call` has written.
    abort_on_panic(|| unsafe { call.cast::<Rc<PendingCall>>().drop_in_place() });
}

/// Pushes the call, the place of the function and the arguments, and returns how many values that are.
///
/// # Safety
/// `l` must be running a call in the VM of a worker.
unsafe fn push_call(
    l: *mut lua_State,
    call: Rc<PendingCall>,
    function: usize,
    arguments: &Copied,
) -> c_int {
    const { assert!(align_of::<Rc<PendingCall>>() <= 8, "Luau aligns to 8 bytes") };
    // SAFETY: as above, and Luau gives it as much memory as this needs.
    unsafe {
        let size = size_of::<Rc<PendingCall>>();
        let memory = lua_newuserdatatagged(l, size, tags::userdata::PENDING_CALL);
        memory.cast::<Rc<PendingCall>>().write(call);
        lua_pushnumber(l, function as f64);
        2 + arguments.push(l)
    }
}

/// The call that is the first argument.
///
/// # Safety
/// `l` must be running a call in the VM of a worker, and the result must not be used after it.
unsafe fn call_argument<'call>(l: *mut lua_State) -> Option<&'call Rc<PendingCall>> {
    // SAFETY: as above. Only `push_call` makes something with this tag.
    unsafe {
        lua_touserdatatagged(l, 1, tags::userdata::PENDING_CALL)
            .cast::<Rc<PendingCall>>()
            .as_ref()
    }
}

/// Answers the call that is the first argument.
///
/// # Safety
/// `l` must be running a call in the VM of a worker.
unsafe fn reply(l: *mut lua_State, result: Reply) {
    // SAFETY: as above.
    unsafe {
        // Then the caller has to hear of that instead.
        end_if_memory_was_refused(l);
        if let Some(call) = call_argument(l) {
            answer_call(call, result);
        }
    }
}

/// Runs a worker from its start to its end, on its own thread. An error goes to [`Serving::fail`].
pub(super) fn serve(new_vm: &NewVm, start: Start, serving: Serving, scope: Arc<Scope>) {
    // The run can have ended while the thread started, and the function of a host can do anything.
    let new = if serving.end.is_over() {
        Err(MUST_END.into())
    } else {
        new_vm()
    };
    let mut vm = match new {
        Ok(vm) => vm,
        Err(error) => {
            // What it has of the budget is of no use any more.
            drop(start);
            serving.fail(&error);
            return;
        }
    };
    let serving = Rc::new(serving);
    let tasks = vm.tasks();
    tasks.serving = Some(serving.clone());
    tasks.run = Some(serving.end.clone());
    // Whatever limits its VM got for workers, it shares those of the script.
    tasks.scope = scope;
    // Dropped as soon as the VM has it.
    let mut path = Some(start.path);
    // SAFETY: the VM is open. `add_globals` gets the state that it needs.
    let result = unsafe {
        vm.run_with(start.script.get(), include_bytes!("../worker.luau"), |l| {
            if let Some(path) = path.take() {
                add_globals(l, &path);
            }
        })
    };
    if let Err(error) = result {
        serving.fail(&error);
    }
}

/// What `worker.luau` uses. It takes them out of its globals before it loads a module. A script can still get one with `debug.info`
/// while that runs, so each must do no harm whatever it is given.
const FUNCTIONS: [(&CStr, lua_CFunction, Option<lua_Continuation>); 7] = [
    (c"ready", ready, None),
    (c"refuse", refuse, None),
    (c"next_call", next_call, Some(finish_wait_for_call)),
    (c"begin", begin, None),
    (c"answer", answer, None),
    (c"fail", fail_call, None),
    (c"spawn", spawn, None),
];

/// Gives `worker.luau` these, and the path of the module.
///
/// # Safety
/// `l` must be the new state for that script, running a protected call.
unsafe fn add_globals(l: *mut lua_State, path: &Copied) {
    // SAFETY: as above, and the functions are sound in any script of a worker.
    unsafe {
        lua_setuserdatadtor(l, tags::userdata::PENDING_CALL, Some(drop_pending_call));
        path.push(l);
        lua_setfield(l, LUA_GLOBALSINDEX, c"path".as_ptr());
        for (name, call, resume) in FUNCTIONS {
            set_function(l, LUA_GLOBALSINDEX, name, NativeFunction { call, resume });
        }
    }
}

/// # Safety
/// `l` must be running a script of a worker.
unsafe fn serving(l: *mut lua_State) -> Rc<Serving> {
    // SAFETY: as above.
    let serving = unsafe { with_tasks(l, |tasks| tasks.serving.clone()) };
    abort_on_panic(|| serving.expect("only workers have the functions that ask for this"))
}

unsafe extern "C-unwind" fn ready(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a list of texts.
    unsafe {
        let names = Copied::read(l, 1, &copy_budget(l));
        end_if_memory_was_refused(l);
        match names {
            Ok(names) => serving(l).is_ready(names),
            Err(failure) => serving(l).fail_with(failure),
        }
    }
    0
}

unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a text.
    unsafe {
        lua_settop(l, 1);
        let problem =
            Copied::read(l, 1, &copy_budget(l)).map_or_else(|failure| failure, Failure::Value);
        end_if_memory_was_refused(l);
        serving(l).fail_with(problem);
    }
    0
}

unsafe extern "C-unwind" fn next_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a number.
    unsafe {
        let serving = serving(l);
        let until_collection = FIRST_COLLECTION
            .saturating_mul(2_u32.saturating_pow(luaL_checknumber(l, 1) as u32))
            .min(LONGEST_BETWEEN_COLLECTIONS);
        wait_for_call(
            l,
            Box::pin(async move {
                let has_come = serving.wait_for_call(until_collection).await;
                let finish: Finish = Box::new(move |state| {
                    if !has_come {
                        // SAFETY: the state is that of this call, and no reference into the VM is held here.
                        collect(state.0);
                        return state.return_boolean(false);
                    }
                    // Only now, so that one which was cancelled until here never runs.
                    let request = match serving.queue.take() {
                        Taken::Request(request) => request,
                        Taken::Nothing => return state.return_boolean(false),
                        Taken::End => return state.return_nothing(),
                    };
                    let call = Rc::new(Cell::new(Some(OpenCall {
                        reply: request.reply,
                        _open: serving.open_calls.clone(),
                    })));
                    serving.next_call.replace(Some(call.clone()));
                    // SAFETY: as above.
                    let count = push_call(state.0, call, request.function, &request.arguments);
                    // An error of Luau does not come to this.
                    serving.next_call.take();
                    state.return_pushed(count)
                });
                finish
            }),
        )
    }
}

unsafe extern "C-unwind" fn begin(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with the call that this coroutine runs from here on.
    unsafe {
        if let Some(call) = call_argument(l) {
            serving(l).begin(l, call);
        }
    }
    0
}

unsafe extern "C-unwind" fn answer(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with the call and the results.
    unsafe {
        let results = read(l, 2, "results");
        reply(l, results);
    }
    0
}

unsafe extern "C-unwind" fn fail_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with the call and an error, and room for a few more values.
    unsafe {
        lua_settop(l, 2);
        let budget = copy_budget(l);
        // First, because a function of the script can make the text, and could change the error.
        let failure = match Copied::read(l, 2, &budget) {
            Ok(value) if lua_type(l, 2) != LUA_TTABLE => Failure::Value(value),
            value => {
                let table = value.ok().map(Box::new);
                push_text_and_schedule_finalizer(l);
                match (Copied::read(l, 3, &budget), table) {
                    (Ok(text), table) => Failure::Shown { table, text },
                    // There may be room for the text alone.
                    (Err(Failure::Full(_)), Some(table)) => {
                        drop(table);
                        Copied::read(l, 3, &budget).map_or_else(
                            |failure| failure,
                            |text| Failure::Shown { table: None, text },
                        )
                    }
                    (Err(failure), _) => failure,
                }
            }
        };
        reply(l, Err(failure));
    }
    0
}
