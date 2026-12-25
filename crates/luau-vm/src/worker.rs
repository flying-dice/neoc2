//! Workers: a script calls the functions of a module that runs in a VM of its own, on a thread of its own, so that both can
//! use a core.
//!
//! The two sides share no memory of Luau. A [`Request`] goes one way and a [`Reply`] the other, each with a copy of the values. The
//! worker's side is a script too, `worker.luau`, which waits for requests as any script waits for something.

use std::{
    cell::Cell,
    ffi::{CStr, CString, c_int, c_void},
    io, mem, ptr,
    rc::Rc,
    sync::{Arc, OnceLock, atomic::AtomicBool, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use luau_sys::*;
use tokio::{
    sync::{
        mpsc::{UnboundedSender, unbounded_channel},
        oneshot,
    },
    time::timeout,
};

use crate::{
    copied::Copied,
    limits::collect,
    schedule::Finish,
    state::{NativeFunction, abort_on_panic, bytes_at, raise, set_function, text_at},
    tags,
    tasks::{
        Tasks, bytes_of_error, cannot_wait, check_can_wait, finish_wait_for_call,
        finish_with_arguments, spawn, wait_for_call, with_tasks,
    },
    typed::drop_panic,
    vm::{Error, Offer, Vm},
    worker::{
        queue::{Full, Queue},
        stop::{STOPPED, Stop},
    },
};

mod queue;
mod stop;

pub(crate) type NewVm = Arc<dyn Fn() -> Result<Vm, Error> + Send + Sync>;

/// The function of Lute's `vm`, for a [`Module`](crate::Module) of a VM with [`Vm::add_workers`].
///
/// `create(path)` loads the module at `path`, as `require` would, but in a new VM on a new thread. It holds up all tasks of the
/// script until then. It returns a table with a function for each one that the module returns, under its name. A call of it waits for the one in
/// the other VM, and others go on. As in Lute, it returns its arguments, which are the same values as before, and then the results. All of them
/// together can be up to 7,000 values. A table can hold more. If a worker is busy, the calls that wait for it can have arguments of 1 GB
/// together, and another one is an error.
///
/// Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these, without their
/// metatables, and not frozen. Everything else, such as a function, is an error.
///
/// A worker ends with the script that started it, whatever it is doing. If Luau finds earlier, when it collects garbage, that
/// nothing can call the worker any more, it ends once it has nothing left to do. An error in a call is one for the caller. One in
/// another task of the worker is [reported](Vm::report_failed_tasks) by its VM, and the script has failed when it ends.
pub fn worker_functions() -> Vec<Offer> {
    // SAFETY: any script may call it.
    vec![unsafe {
        Offer::without_integers(
            c"create",
            NativeFunction {
                call: create,
                resume: None,
            },
        )
    }]
}

struct Request {
    /// Its place among the functions of the worker, from 1.
    function: usize,
    arguments: Copied,
    reply: oneshot::Sender<Reply>,
}

type Reply = Result<Copied, Failure>;

/// An error on its way to another VM.
struct Failure {
    /// What a script raised, if it can be copied. Nothing for a message that comes from Rust.
    value: Option<Copied>,
    text: Vec<u8>,
}

impl<Text: Into<Vec<u8>>> From<Text> for Failure {
    fn from(text: Text) -> Self {
        Self {
            value: None,
            text: text.into(),
        }
    }
}

/// Why a worker has ended, once it has with an error. It stays empty in one that just ends.
type EndReason = Arc<OnceLock<Error>>;

/// More would not fit on the stack of Luau's C functions, together with what the worker puts there.
const MAX_VALUES: c_int = 7000;

/// What the arguments of all calls that a worker has not begun can have, unless there is only one. They are copies, which Luau does not
/// count as memory of the script.
const MOST_WAITING_BYTES: usize = 1 << 30;

/// What the functions of a worker have in the VM of its caller, and each call. The worker can end when all of them are gone.
struct WorkerHandle {
    queue: Arc<Queue<Request>>,
    end_reason: EndReason,
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.queue.close();
    }
}

/// The workers of a script.
#[derive(Default)]
pub(crate) struct Workers {
    running: Vec<Worker>,
    /// Ends the script with the first error that comes in here. Nothing before it starts its first worker.
    failures: Option<UnboundedSender<Error>>,
}

/// What a script is to the one that started it, if it is a worker itself.
#[derive(Default)]
pub(crate) struct Role {
    /// How many workers wait for each other to load, this one included.
    depth: usize,
    /// Nothing if it is not a worker.
    stop: Option<Arc<Stop>>,
}

impl Role {
    /// Whether the script is a worker that has been stopped.
    pub fn is_stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|stop| stop.is_stopped())
    }
}

struct Worker {
    thread: JoinHandle<()>,
    stop: Arc<Stop>,
    /// Wakes it if it waits. It ends when this is dropped.
    _alive: oneshot::Sender<()>,
    end_reason: EndReason,
}

impl Worker {
    /// Stops it, whatever it is doing. Its thread is there until it notices.
    fn stop(self) -> JoinHandle<()> {
        self.stop.stop();
        self.thread
    }
}

impl Workers {
    /// Also forgets those that have ended, unless they failed.
    fn add(&mut self, worker: Worker) {
        self.running
            .retain(|worker| !worker.thread.is_finished() || worker.end_reason.get().is_some());
        self.running.push(worker);
    }

    /// Ends them, and waits for that. Returns the first error of those that had ended by themselves.
    pub fn end(self) -> Result<(), Error> {
        let failure = self
            .running
            .iter()
            .find_map(|worker| worker.end_reason.get().cloned());
        let threads: Vec<_> = self.running.into_iter().map(Worker::stop).collect();
        for thread in threads {
            join(thread);
        }
        failure.map_or(Ok(()), Err)
    }
}

/// Rust has shown the panic already, if there was one.
fn join(thread: JoinHandle<()>) {
    if let Err(panic) = thread.join() {
        drop_panic(panic);
    }
}

/// How many workers can be loading inside each other. One that starts itself would go on until the memory is full.
const MAX_DEPTH: usize = 20;

unsafe extern "C-unwind" fn create(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values. Each index is of something pushed here.
    abort_on_panic(|| unsafe {
        luaL_checklstring(l, 1, ptr::null_mut());
        let path = bytes_at(l, 1).to_vec();
        let (handle, names) = match start_worker(l, path) {
            Ok(worker) => worker,
            Err(problem) => raise(l, &problem),
        };
        lua_settop(l, 0);
        lua_createtable(l, 0, names.len().try_into().unwrap_or(0));
        push_worker_handle(l, handle);
        for (index, name) in names.iter().enumerate() {
            // `State::function_name` takes the name from the first upvalue, as for all functions.
            lua_pushlstring(l, name.as_ptr().cast(), name.len());
            lua_pushvalue(l, -1);
            lua_pushvalue(l, 2);
            lua_pushnumber(l, (index + 1) as f64);
            lua_pushcclosurek(
                l,
                Some(call),
                c"worker".as_ptr(),
                3,
                Some(finish_with_arguments),
            );
            lua_rawset(l, 1);
        }
        lua_settop(l, 1);
        1
    })
}

/// # Safety
/// `l` must be running a call.
unsafe fn start_worker(
    l: *mut lua_State,
    path: Vec<u8>,
) -> Result<(Arc<WorkerHandle>, Names), String> {
    // SAFETY: as above.
    unsafe {
        let new_vm =
            with_tasks(l, |tasks| tasks.new_vm.clone()).ok_or("this program has no workers")?;
        // Lute's words, for a call that no script makes itself, as in `pcall(vm.create, path)`.
        let script = script_of_caller(l).ok_or(
            "Failed to spawn, target module error: require is not supported in this context\nstacktrace:\n",
        )?;
        let depth = with_tasks(l, |tasks| tasks.role.depth) + 1;
        if depth > MAX_DEPTH {
            return Err("too many workers that start another one while they load".into());
        }
        let failures = with_tasks(l, failures_of).map_err(|error| cannot_wait(&error))?;
        let origin = Origin {
            script,
            path,
            depth,
            has_failed_task: with_tasks(l, |tasks| tasks.has_failed_task.clone()),
        };
        let Started {
            worker,
            handle,
            names,
        } = spawn_worker(new_vm, origin, failures)?;
        let (outer_stop, limiter) =
            with_tasks(l, |tasks| (tasks.role.stop.clone(), tasks.limiter.clone()));
        let must_end =
            || limiter.is_too_late() || outer_stop.as_ref().is_some_and(|stop| stop.is_stopped());
        match wait_until_ready(&names, must_end) {
            Ok(names) => {
                with_tasks(l, |tasks| tasks.workers.add(worker));
                Ok((handle, names))
            }
            Err(problem) => {
                // Its module can have started tasks before it was refused.
                join(worker.stop());
                Err(problem)
            }
        }
    }
}

/// One channel for all workers of a script. So a script that starts them in a loop, and never waits, fills no memory with what
/// watches them.
fn failures_of(tasks: &mut Tasks) -> io::Result<UnboundedSender<Error>> {
    if let Some(failures) = &tasks.workers.failures {
        return Ok(failures.clone());
    }
    let (failures, mut received) = unbounded_channel();
    tasks
        .schedule
        .watch(async move { received.recv().await.map_or(Ok(()), Err) })?;
    Ok(tasks.workers.failures.insert(failures).clone())
}

struct Started {
    worker: Worker,
    handle: Arc<WorkerHandle>,
    names: mpsc::Receiver<Result<Names, String>>,
}

fn spawn_worker(
    new_vm: NewVm,
    origin: Origin,
    failures: UnboundedSender<Error>,
) -> Result<Started, String> {
    let end_reason = EndReason::default();
    let stop = Arc::new(Stop::default());
    let queue = Arc::new(Queue::new(MOST_WAITING_BYTES));
    let (alive, starter) = oneshot::channel();
    let (ready, names) = mpsc::channel();
    let serve_and_report = {
        let stop = stop.clone();
        let end_reason = end_reason.clone();
        let queue = queue.clone();
        move || {
            let serving = Serving {
                queue,
                ready: Cell::new(Some(ready)),
                has_failed_to_start: Cell::new(false),
                end_reason,
                open_calls: Rc::default(),
            };
            if let Err(error) = serve(&new_vm, &origin, serving, starter, &stop)
                && !stop.is_stopped()
            {
                // Who started this may have ended already.
                let _ = failures.send(error);
            }
        }
    };
    let thread = thread::Builder::new()
        .stack_size(Vm::STACK_SIZE)
        .spawn(serve_and_report)
        .map_err(|error| format!("cannot start a thread: {error}"))?;
    Ok(Started {
        worker: Worker {
            thread,
            stop,
            _alive: alive,
            end_reason: end_reason.clone(),
        },
        handle: Arc::new(WorkerHandle { queue, end_reason }),
        names,
    })
}

/// Holds up the script, unless that must end.
fn wait_until_ready(
    names: &mpsc::Receiver<Result<Names, String>>,
    must_end: impl Fn() -> bool,
) -> Result<Names, String> {
    loop {
        // Luau cannot interrupt this, so it looks for itself now and then.
        match names.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("the worker ended before it was ready".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) if must_end() => {
                return Err("the script must end".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Where a worker comes from.
struct Origin {
    /// The name of the script that started it, from which its module is looked for.
    script: CString,
    path: Vec<u8>,
    depth: usize,
    /// That of the script.
    has_failed_task: Arc<AtomicBool>,
}

/// The worker's side of its calls.
pub(crate) struct Serving {
    queue: Arc<Queue<Request>>,
    /// For the names of the functions, once.
    ready: Cell<Option<Ready>>,
    has_failed_to_start: Cell<bool>,
    end_reason: EndReason,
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

/// Of the functions of a worker, in the order of their places.
type Names = Vec<Box<[u8]>>;
type Ready = mpsc::Sender<Result<Names, String>>;

impl Drop for Serving {
    fn drop(&mut self) {
        self.queue.close_and_clear();
    }
}

impl Serving {
    /// Returns `false` if there was a result before, or if nobody waits for one any more.
    fn report_start(&self, result: Result<Names, String>) -> bool {
        let ready = self.ready.take();
        // It fails if the script was stopped while it waited for this.
        ready.is_some_and(|ready| ready.send(result).is_ok())
    }

    /// Tells why the worker ends: whoever starts it, for whom it is an error of `create`, or else its callers. The first reason
    /// counts.
    pub fn fail(&self, error: &Error) {
        if self.report_start(Err(error.clone())) {
            self.has_failed_to_start.set(true);
        }
        if !self.has_failed_to_start.get() {
            let _ = self.end_reason.set(error.clone());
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
        let memory = lua_newuserdatatagged(l, size_of::<PendingCall>(), tags::PENDING_CALL);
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
/// `l` must be running a call.
unsafe fn reply(l: *mut lua_State, reply: Reply) {
    // SAFETY: as above. Only `push_request` makes something with this tag.
    unsafe {
        let call = lua_touserdatatagged(l, 1, tags::PENDING_CALL).cast::<PendingCall>();
        if let Some(call) = call.as_ref().and_then(Cell::take) {
            // It fails if the caller was cancelled.
            let _ = call.reply.send(reply);
        }
    }
}

/// Runs a worker from its start to its end, on its own thread.
fn serve(
    new_vm: &NewVm,
    origin: &Origin,
    serving: Serving,
    starter: oneshot::Receiver<()>,
    stop: &Arc<Stop>,
) -> Result<(), Error> {
    let mut vm = match new_vm() {
        Ok(vm) => vm,
        Err(error) => {
            serving.report_start(Err(error));
            return Ok(());
        }
    };
    let serving = Rc::new(serving);
    let tasks = vm.tasks();
    tasks.serving = Some(serving.clone());
    tasks.role.depth = origin.depth;
    tasks.role.stop = Some(stop.clone());
    tasks.has_failed_task = origin.has_failed_task.clone();
    let stopped = async {
        // Nothing is ever sent, so this is the end of the script that started this.
        let _ = starter.await;
        Err(STOPPED.into())
    };
    let watched = tasks
        .schedule
        .watch(stopped)
        .map_err(|error| cannot_wait(&error));
    // SAFETY: the VM is open, and stays so until this is detached below. `add_globals` gets the state that it needs.
    let result = watched.and_then(|()| unsafe {
        stop.attach(vm.main());
        let result = vm.run_with(&origin.script, include_bytes!("worker.luau"), |l| {
            add_globals(l, &origin.path);
        });
        stop.detach();
        result
    });
    let Err(error) = result else {
        return Ok(());
    };
    serving.fail(&error);
    if serving.has_failed_to_start.get() {
        return Ok(());
    }
    Err(error)
}

/// What `worker.luau` uses. Nothing else sees them, because it takes them out of its globals before it loads a module.
const FUNCTIONS: [(&CStr, lua_CFunction, Option<lua_Continuation>); 6] = [
    (c"ready", ready, None),
    (c"refuse", refuse, None),
    (c"next_call", next_call, Some(finish_wait_for_call)),
    (c"answer", answer, None),
    (c"fail", fail, None),
    (c"spawn", spawn, None),
];

/// Gives `worker.luau` these, and the path of the module.
///
/// # Safety
/// `l` must be the new state for that script, running a protected call.
unsafe fn add_globals(l: *mut lua_State, path: &[u8]) {
    // SAFETY: as above, and the functions are sound in any script of a worker.
    unsafe {
        lua_setuserdatadtor(l, tags::PENDING_CALL, Some(drop_pending_call));
        lua_pushlstring(l, path.as_ptr().cast(), path.len());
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
        let mut names = Vec::new();
        while lua_rawgeti(l, 1, names.len() as c_int + 1) == LUA_TSTRING {
            names.push(bytes_at(l, -1).into());
            lua_settop(l, 1);
        }
        // Nobody waits for it to load any more. So a module that starts itself in a deferred task goes on without a limit.
        with_tasks(l, |tasks| tasks.role.depth = 0);
        serving(l).report_start(Ok(names));
    }
    0
}

unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a text.
    unsafe { serving(l).report_start(Err(text_at(l, 1))) };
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
        let results = read(l, 2, "results").map_err(Failure::from);
        reply(l, results);
    }
    0
}

unsafe extern "C-unwind" fn fail(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with the call and an error, and room for a few more values.
    unsafe {
        lua_settop(l, 2);
        // First, because a function of the script can make the text, and could change the error.
        let value = Copied::read(l, 2).ok();
        let text = bytes_of_error(l);
        reply(l, Err(Failure { value, text }));
    }
    0
}

/// Copies the arguments or results from `first` on.
///
/// # Safety
/// `l` must be running a call.
unsafe fn read(l: *mut lua_State, first: c_int, what: &str) -> Result<Copied, String> {
    // SAFETY: as above.
    unsafe {
        if lua_gettop(l) - first + 1 > MAX_VALUES {
            return Err(format!("a worker has room for {MAX_VALUES} {what}"));
        }
        Copied::read(l, first)
    }
}

/// A function of a worker, for the script that started it. Its upvalues are its name, a [`WorkerHandle`], and its place.
unsafe extern "C-unwind" fn call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, and `create` made the upvalues.
    unsafe {
        // Before the worker gets something to do.
        check_can_wait(l);
        let arguments = read(l, 1, "arguments").unwrap_or_else(|problem| raise(l, &problem));
        let handle = (*lua_touserdata(l, FIRST_UPVALUE - 1).cast::<Arc<WorkerHandle>>()).clone();
        let (reply, answer) = oneshot::channel();
        // If the worker has ended, this drops the request, and so there is no answer.
        let bytes = arguments.bytes();
        let request = Request {
            function: luaL_checknumber(l, FIRST_UPVALUE - 2) as usize,
            arguments,
            reply,
        };
        let place = handle.queue.add(request, bytes).unwrap_or_else(|Full| {
            raise(
                l,
                "the calls that this worker has not begun already have arguments of 1 GB: wait for some of them first",
            )
        });
        wait_for_call(
            l,
            Box::pin(async move {
                // Dropped with this call, so a cancelled one never runs unless it has begun.
                let _place = place;
                let answer = answer.await.unwrap_or_else(|_| {
                    let reason = handle
                        .end_reason
                        .get()
                        .map_or("nothing in the worker goes on with this call", |error| {
                            error
                        });
                    Err(reason.into())
                });
                let finish: Finish = Box::new(move |state| {
                    match answer {
                    Ok(results) if state.argument_count() + results.count() > MAX_VALUES => {
                        state.raise(&format!(
                            "a call of a worker has room for {MAX_VALUES} arguments and results together"
                        ))
                    }
                    Ok(results) => state.return_after_arguments(&results),
                    Err(Failure { value, text }) => state.raise_copy(value.as_ref(), &text),
                }
                });
                finish
            }),
        )
    }
}

/// # Safety
/// `l` must be running a call, with room for one value.
unsafe fn push_worker_handle(l: *mut lua_State, handle: Arc<WorkerHandle>) {
    unsafe extern "C-unwind" fn drop_worker_handle(_: *mut lua_State, handle: *mut c_void) {
        // SAFETY: Luau calls this once, for what is written below.
        abort_on_panic(|| unsafe { handle.cast::<Arc<WorkerHandle>>().drop_in_place() });
    }
    const {
        assert!(
            align_of::<Arc<WorkerHandle>>() <= 8,
            "Luau aligns to 8 bytes"
        )
    };
    // SAFETY: as above, and Luau gives it as much memory as this needs.
    unsafe {
        let memory =
            lua_newuserdatadtor(l, size_of::<Arc<WorkerHandle>>(), Some(drop_worker_handle));
        memory.cast::<Arc<WorkerHandle>>().write(handle);
    }
}

/// The name of the script or module that made the running call, as `require` finds it. Nothing if none did, but a function such as `pcall`.
///
/// # Safety
/// `l` must be running a call.
unsafe fn script_of_caller(l: *mut lua_State) -> Option<CString> {
    let mut info = mem::MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. Luau fills in the two fields read here, whose texts end with a zero and are copied at once.
    unsafe {
        if lua_getinfo(l, 1, c"s".as_ptr(), info.as_mut_ptr()) == 0 {
            return None;
        }
        let info = info.as_ptr();
        (CStr::from_ptr((*info).what) != c"C").then(|| CStr::from_ptr((*info).source).to_owned())
    }
}

#[cfg(test)]
mod tests;
