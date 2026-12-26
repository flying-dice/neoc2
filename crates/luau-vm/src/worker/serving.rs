//! The worker's side of its calls.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::BTreeMap,
    ffi::{CStr, c_int, c_void},
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};

use luau_sys::*;
use tokio::{sync::oneshot, time::timeout};

use super::{
    NewVm, Outcome, copy_budget,
    message::{Reply, Request, Start},
    queue::Queue,
    read,
    scope::Scope,
};
use crate::{
    budget::Budget,
    copied::{Copied, Failure},
    limits::{Limiter, collect},
    run_end::{MUST_END, Reason, RunEnd},
    schedule::{Coroutine, Finish},
    state::{NativeFunction, abort_on_panic, set_function},
    tags,
    tasks::{
        finish_wait_for_call, push_text_and_schedule_finalizer, spawn, wait_for_call, with_tasks,
    },
    vm::Error,
};

/// What a worker has of its calls.
pub(crate) struct Serving {
    queue: Arc<Queue<Request>>,
    /// Nothing once whoever starts this has its answer.
    loading: RefCell<Option<Loading>>,
    end: RunEnd,
    /// That of its VM, once there is one.
    limiter: OnceCell<Rc<Limiter>>,
    outcome: Arc<Outcome>,
    /// That of the script, for the calls.
    pub copy_budget: Arc<Budget>,
    /// Has a clone in each call without an answer.
    open_calls: Rc<()>,
    /// The calls that have begun, by the coroutine that runs each. It may be gone without a word if nothing goes on with it.
    running: RefCell<BTreeMap<Coroutine, Weak<PendingCall>>>,
    /// The call that is out of the queue and not yet with `worker.luau`. If there is no memory for that, it stays here until the worker has ended,
    /// so that its caller can find out why.
    next_call: RefCell<Option<Rc<PendingCall>>>,
    /// Calls that ended without an answer because the worker ends. They stay for the same reason.
    unanswered: RefCell<Vec<Rc<PendingCall>>>,
    /// Whether this could not start. Nothing that goes wrong from then on is a matter of the script.
    is_refused: Cell<bool>,
}

/// A worker that is loading its module.
struct Loading {
    /// For the names of the functions.
    ready: oneshot::Sender<Reply>,
    /// Whether a task has failed that the script does not know of yet.
    has_failed_task: bool,
}

/// What a worker does next.
enum Next {
    Serve {
        call: Rc<PendingCall>,
        /// Its place, from 1.
        function: usize,
        arguments: Copied,
    },
    /// Look for calls that nothing goes on with. Luau only does so when a script makes something, and an idle worker makes nothing.
    Collect,
    End,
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
        outcome: Arc<Outcome>,
        copy_budget: Arc<Budget>,
    ) -> Self {
        Self {
            queue,
            loading: RefCell::new(Some(Loading {
                ready,
                has_failed_task: false,
            })),
            end,
            limiter: OnceCell::new(),
            outcome,
            copy_budget,
            open_calls: Rc::default(),
            running: RefCell::default(),
            next_call: RefCell::default(),
            unanswered: RefCell::default(),
            is_refused: Cell::new(false),
        }
    }

    /// Tells whoever starts this. Does nothing if that has its answer. A worker that cannot start ends here, whatever its module has begun: the
    /// script has the reason, and nothing that goes wrong later is a matter of it.
    fn report_start(&self, result: impl FnOnce() -> Reply) {
        let loading = self.loading.take();
        if let Some(loading) = loading {
            let result = result();
            if result.is_err() {
                self.is_refused.set(true);
                self.end.end();
            } else if loading.has_failed_task {
                self.outcome.task_failed();
            }
            // It fails if the script had to end while it waited for this.
            let _ = loading.ready.send(result);
        }
    }

    /// Tells why the worker ends. For one that has not started, that is an error of `create`. Otherwise the script
    /// has failed, also if it ends as soon as a caller has heard of it. A worker that was told to end has not failed.
    pub fn fail(&self, error: &Error) {
        let copy = || Failure::of_text(error, &self.copy_budget);
        self.report_start(|| Err(copy()));
        // Its end can also have come of a limit while it was loading.
        if self.is_refused.get() || self.end.reason() == Some(Reason::Stopped) {
            return;
        }
        let failure = match copy() {
            // It is too late to wait for calls, as that would say.
            Failure::Full(_) => {
                Failure::Fixed("a worker has failed, and there is no room to say why")
            }
            failure => failure,
        };
        self.outcome.worker_failed(failure.into());
    }

    /// Whether something has stopped the worker. Then nobody may hear anything of it before [`Self::fail`] has told why, because they could go on
    /// with that. A limit of memory stops it a moment before its run is over.
    fn is_over(&self) -> bool {
        self.end.is_over()
            || self
                .limiter
                .get()
                .is_some_and(|limiter| limiter.was_stopped())
    }

    /// Tells whoever starts this what its module says: that it is ready, or why it cannot start.
    fn tell_start(&self, result: Reply) {
        if !self.is_over() {
            self.report_start(|| result);
        }
    }

    /// Gives a caller its answer, if it has none. This is the only way to do that. If the worker is over, the call stays open.
    fn answer(&self, call: &PendingCall, result: Reply) {
        if self.is_over() {
            return;
        }
        if let Some(call) = call.take() {
            // It fails if the caller was cancelled, or its script has ended. Then this drops the copies.
            let _ = call.reply.send(result);
        }
    }

    /// For an error that a task of the worker did not catch. If the worker cannot start, only the error of `create` counts.
    pub fn task_failed(&self) {
        match &mut *self.loading.borrow_mut() {
            Some(loading) => loading.has_failed_task = true,
            None => self.outcome.task_failed(),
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

    /// Tells the caller if this one ran a call that has no answer yet. If the worker ends for that, the caller hears why instead.
    pub fn coroutine_ended(&self, coroutine: Coroutine) {
        let call = self.running.borrow_mut().remove(&coroutine);
        let Some(call) = call.and_then(|call| call.upgrade()) else {
            return;
        };
        self.answer(&call, Err(Failure::Fixed("the call was cancelled")));
        self.keep_open(call);
    }

    /// Keeps a call that has no answer until the worker has ended.
    fn keep_open(&self, call: Rc<PendingCall>) {
        let open = call.take();
        if open.is_some() {
            call.set(open);
            self.unanswered.borrow_mut().push(call);
        }
    }

    /// Waits for a call, or for the end when nobody can call any more.
    async fn next(&self, until_collection: Duration) -> Next {
        let request = self.queue.next();
        let request = if Rc::strong_count(&self.open_calls) > 1 {
            match timeout(until_collection, request).await {
                Ok(request) => request,
                Err(_) => return Next::Collect,
            }
        } else {
            request.await
        };
        let Some(request) = request else {
            return Next::End;
        };
        let call = Rc::new(Cell::new(Some(OpenCall {
            reply: request.reply,
            _open: self.open_calls.clone(),
        })));
        self.next_call.replace(Some(call.clone()));
        Next::Serve {
            call,
            function: request.function,
            arguments: request.arguments,
        }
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

unsafe extern "C-unwind" fn drop_pending_call(l: *mut lua_State, call: *mut c_void) {
    // SAFETY: Luau calls this once, for what `push_call` has written, in the VM of a worker.
    abort_on_panic(|| unsafe {
        let call = call.cast::<Rc<PendingCall>>().read();
        let serving = serving(l);
        // Not `Serving::is_over`: in a collection, a refusal of memory does not count yet.
        if serving.end.is_over() {
            serving.keep_open(call);
        }
    });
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
    if let Some(call) = unsafe { call_argument(l) } {
        // SAFETY: as above.
        unsafe { serving(l).answer(call, result) };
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
    tasks.end = serving.end.clone();
    tasks.outcome = serving.outcome.clone();
    let _ = serving.limiter.set(tasks.limiter.clone());
    if let Some(workers) = &mut tasks.workers {
        // Whatever limits its VM got for workers, it shares those of the script.
        workers.scope = scope;
    }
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
        serving(l).tell_start(names);
    }
    0
}

unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a text.
    unsafe {
        lua_settop(l, 1);
        let problem =
            Copied::read(l, 1, &copy_budget(l)).map_or_else(|failure| failure, Failure::Value);
        serving(l).tell_start(Err(problem));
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
                let next = serving.next(until_collection).await;
                let finish: Finish = Box::new(move |state| match next {
                    // SAFETY: the state is that of this call.
                    Next::Serve {
                        call,
                        function,
                        arguments,
                    } => {
                        let count = push_call(state.0, call, function, &arguments);
                        // An error of Luau does not come to this.
                        serving.next_call.take();
                        state.return_pushed(count)
                    }
                    Next::Collect => {
                        // SAFETY: as above, and no reference into the VM is held here.
                        collect(state.0);
                        state.return_boolean(false)
                    }
                    Next::End => state.return_nothing(),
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

#[cfg(test)]
mod tests {
    use tokio::sync::oneshot::error::TryRecvError;

    use super::*;

    fn serving(end: &RunEnd) -> (Serving, oneshot::Receiver<Reply>) {
        let (ready, answer) = oneshot::channel();
        let outcome = Arc::new(Outcome::new(RunEnd::new()));
        let queue = Arc::new(Queue::new());
        let budget = Budget::new(1 << 20);
        (
            Serving::new(queue, ready, end.clone(), outcome, budget),
            answer,
        )
    }

    /// Its time can be up while the names of its functions are copied. That is an error of `create` then, and not the end of the script.
    #[test]
    fn a_worker_that_is_over_is_not_ready() {
        let end = RunEnd::new();
        let (serving, mut answer) = serving(&end);
        end.end_for(Reason::Limit);
        serving.tell_start(Err(Failure::Fixed("too early")));
        assert!(answer.try_recv().is_err());
        serving.fail(&"too late".into());
        let failure = answer.try_recv().unwrap().err().unwrap();
        assert_eq!(failure.to_string(), "too late");
        assert!(serving.outcome.worker_failure().is_none());
    }

    /// Its caller could go on before [`Serving::fail`] has ended the script.
    #[test]
    fn a_worker_that_is_over_answers_no_call() {
        let end = RunEnd::new();
        let (serving, _start) = serving(&end);
        let call = || {
            let (reply, answer) = oneshot::channel();
            let _open = serving.open_calls.clone();
            (Cell::new(Some(OpenCall { reply, _open })), answer)
        };
        let (first, mut answer) = call();
        serving.answer(&first, Err(Failure::Fixed("no")));
        assert!(answer.try_recv().is_ok());
        let (second, mut answer) = call();
        end.end_for(Reason::Limit);
        serving.answer(&second, Err(Failure::Fixed("no")));
        assert_eq!(answer.try_recv().err(), Some(TryRecvError::Empty));
    }
}
