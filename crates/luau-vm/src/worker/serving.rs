//! The worker's side of its calls.

use std::{
    cell::Cell,
    ffi::{CStr, c_int, c_void},
    rc::Rc,
    sync::{Arc, mpsc},
    time::Duration,
};

use luau_sys::*;
use tokio::{sync::oneshot, time::timeout};

use super::{
    NewVm, Outcome, copy_budget,
    message::{Reply, Request, Start},
    queue::Queue,
    read,
    scope::{Member, WorkerId},
    stop::STOPPED,
};
use crate::{
    budget::Budget,
    copied::{Copied, Failure},
    limits::collect,
    schedule::Finish,
    state::{NativeFunction, abort_on_panic, set_function},
    tags,
    tasks::{
        cannot_wait, finish_wait_for_call, push_text_and_schedule_finalizer, spawn, wait_for_call,
        with_tasks,
    },
    vm::Error,
};

/// What a worker has of its calls.
pub(crate) struct Serving {
    queue: Arc<Queue<Request>>,
    /// For the names of the functions, once.
    ready: Cell<Option<mpsc::Sender<Reply>>>,
    /// Whether a task has failed that the script does not know of yet, because the worker has not started.
    has_failed_task: Cell<bool>,
    outcome: Arc<Outcome>,
    worker: Member,
    /// Has a clone in each call without an answer.
    open_calls: Rc<()>,
}

/// What a worker does next.
enum Next {
    Serve(Request),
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
        ready: mpsc::Sender<Reply>,
        outcome: Arc<Outcome>,
        worker: Member,
    ) -> Self {
        Self {
            queue,
            ready: Cell::new(Some(ready)),
            has_failed_task: Cell::new(false),
            outcome,
            worker,
            open_calls: Rc::default(),
        }
    }

    /// Tells whoever starts this. Does nothing if that has its answer. A worker that cannot start ends here, whatever its module has begun: the
    /// script has the reason, and nothing that goes wrong later is a matter of it.
    fn report_start(&self, result: impl FnOnce() -> Reply) {
        if let Some(ready) = self.ready.take() {
            let result = result();
            if result.is_err() {
                self.worker.stop.stop();
            } else if self.has_failed_task.get() {
                self.outcome.task_failed();
            }
            // It fails if the script was stopped while it waited for this.
            let _ = ready.send(result);
        }
    }

    /// Tells why the worker ends. For one that has not started, that is an error of `create`. Otherwise the script
    /// has failed, also if it ends as soon as a caller has heard of it. A worker that [is stopped](Self::is_stopped) has not failed.
    pub fn fail(&self, error: &Error) {
        let copy = || Failure::of_text(error, self.copy_budget());
        self.report_start(|| Err(copy()));
        if self.is_stopped() {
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

    /// For an error that a task of the worker did not catch. If the worker cannot start, only the error of `create` counts.
    pub fn task_failed(&self) {
        if self.has_reported_start() {
            self.outcome.task_failed();
        } else {
            self.has_failed_task.set(true);
        }
    }

    fn has_reported_start(&self) -> bool {
        // A `Cell` shows what is in it only to those who take it out.
        let ready = self.ready.take();
        let has_reported = ready.is_none();
        self.ready.set(ready);
        has_reported
    }

    /// That of the script, for the calls.
    pub fn copy_budget(&self) -> &Arc<Budget> {
        &self.worker.scope.copy_budget
    }

    pub fn worker_id(&self) -> WorkerId {
        self.worker.id
    }

    pub fn stop_below(&self) {
        self.worker.scope.stop_below(self.worker.id);
    }

    /// Whether this has been told to end: its script has ended, nobody waits for its start any more, or it could not start.
    pub fn is_stopped(&self) -> bool {
        self.worker.stop.is_stopped()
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
        request.map_or(Next::End, Next::Serve)
    }
}

/// A call of the worker, as `worker.luau` holds it. It can be answered once. The caller hears of it when Luau has collected this
/// without an answer. Scripts cannot make one, or get at that of another call.
type PendingCall = Cell<Option<OpenCall>>;

struct OpenCall {
    reply: oneshot::Sender<Reply>,
    /// Counts it in [`Serving::open_calls`].
    _open: Rc<()>,
}

unsafe extern "C-unwind" fn drop_pending_call(_: *mut lua_State, call: *mut c_void) {
    // SAFETY: Luau calls this once, for what `push_request` has written.
    abort_on_panic(|| unsafe { call.cast::<PendingCall>().drop_in_place() });
}

/// Pushes the call, the place of the function and the arguments, and returns how many values that are.
///
/// # Safety
/// `l` must be running a call in the VM of a worker.
unsafe fn push_request(l: *mut lua_State, request: Request, open: Rc<()>) -> c_int {
    const { assert!(align_of::<PendingCall>() <= 8, "Luau aligns to 8 bytes") };
    // SAFETY: as above, and Luau gives it as much memory as this needs.
    unsafe {
        let memory =
            lua_newuserdatatagged(l, size_of::<PendingCall>(), tags::userdata::PENDING_CALL);
        memory.cast::<PendingCall>().write(Cell::new(Some(OpenCall {
            reply: request.reply,
            _open: open,
        })));
        lua_pushnumber(l, request.function as f64);
        2 + request.arguments.push(l)
    }
}

/// Answers the call that is the first argument. Does nothing if it has its answer.
///
/// # Safety
/// `l` must be running a call in the VM of a worker.
unsafe fn reply(l: *mut lua_State, result: Reply) {
    // SAFETY: as above. Only `push_request` makes something with this tag.
    unsafe {
        let call = lua_touserdatatagged(l, 1, tags::userdata::PENDING_CALL).cast::<PendingCall>();
        if let Some(call) = call.as_ref().and_then(Cell::take) {
            // It fails if the caller was cancelled, or its script has ended. Then this drops the copies.
            let _ = call.reply.send(result);
        }
    }
}

/// Runs a worker from its start to its end, on its own thread. An error goes to [`Serving::fail`].
pub(super) fn serve(new_vm: &NewVm, start: Start, serving: Serving) {
    let mut vm = match new_vm() {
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
    tasks.outcome = start.outcome;
    if let Some(workers) = &mut tasks.workers {
        // Whatever limits its VM got for workers, it shares those of the script.
        workers.scope = serving.worker.scope.clone();
    }
    let stop = serving.worker.stop.clone();
    let stopped = {
        let stop = stop.clone();
        async move {
            stop.stopped().await;
            Err(STOPPED.into())
        }
    };
    let watched = tasks
        .schedule
        .watch(stopped)
        .map_err(|error| cannot_wait(&error));
    // Dropped as soon as the VM has it.
    let mut path = Some(start.path);
    // SAFETY: the VM is open, and stays so until this is detached below. `add_globals` gets the state that it needs.
    let result = watched.and_then(|()| unsafe {
        stop.attach(vm.main());
        let result = vm.run_with(start.script.get(), include_bytes!("../worker.luau"), |l| {
            if let Some(path) = path.take() {
                add_globals(l, &path);
            }
        });
        stop.detach();
        result
    });
    if let Err(error) = result {
        serving.fail(&error);
    }
}

/// What `worker.luau` uses. It takes them out of its globals before it loads a module. A script can still get one with `debug.info`
/// while that runs, so each must do no harm whatever it is given.
const FUNCTIONS: [(&CStr, lua_CFunction, Option<lua_Continuation>); 6] = [
    (c"ready", ready, None),
    (c"refuse", refuse, None),
    (c"next_call", next_call, Some(finish_wait_for_call)),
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
        serving(l).report_start(|| names);
    }
    0
}

unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a text.
    unsafe {
        let problem =
            Copied::read(l, 1, &copy_budget(l)).map_or_else(|failure| failure, Failure::Value);
        serving(l).report_start(|| Err(problem));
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
                    Next::Serve(request) => {
                        let count = push_request(state.0, request, serving.open_calls.clone());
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
