//! Workers: a script calls the functions of a module that runs in a VM of its own, on a thread of its own, so that both can
//! use a core.
//!
//! The two sides share no memory of Luau. A [`Request`] goes one way and a [`Reply`] the other, each with a copy of the values. The
//! worker's side is a script too, `worker.luau`, which waits for requests as any script waits for something.

use std::{
    ffi::{CStr, CString, c_int, c_void},
    io, mem, ptr,
    sync::{Arc, OnceLock, atomic::AtomicBool, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use luau_sys::*;
use tokio::sync::{
    mpsc::{UnboundedSender, unbounded_channel},
    oneshot,
};

use crate::{
    budget::{Budget, Full, Room},
    copied::Copied,
    limits::collect,
    schedule::Finish,
    state::{NativeFunction, abort_on_panic, raise},
    tasks::{Tasks, cannot_wait, check_can_wait, finish_with_arguments, wait_for_call, with_tasks},
    typed::drop_quietly,
    vm::{Error, Offer, Vm},
};
use queue::Queue;
use scope::{Refused, Scope, Slot, WorkerId};
use serving::serve;

pub use scope::WorkerLimits;
pub(crate) use serving::Serving;

mod queue;
mod scope;
mod serving;
mod stop;

pub(crate) type NewVm = Arc<dyn Fn() -> Result<Vm, Error> + Send + Sync>;

/// The function of Lute's `vm`, for a [`Module`](crate::Module) of a VM with [`Vm::add_workers`].
///
/// `create(path)` loads the module at `path`, as `require` would, but in a new VM on a new thread. It holds up all tasks of the
/// script until then. It returns a table with a function for each one that the module returns under a text as its key. A call of it waits for the one in
/// the other VM, and others go on. As in Lute, it returns its arguments, which are the same values as before, and then the results. All of them
/// together can be up to 7,000 values. A table can hold more.
///
/// Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these, without their
/// metatables, and not frozen. Everything else, such as a function, is an error.
///
/// [`WorkerLimits`] say how many workers there can be, and how much memory the copies can have. What goes beyond is an error for the script too.
///
/// A worker ends with the script that started it, whatever it is doing. Only a function of Rust that blocks cannot be stopped: the script waits
/// 5 seconds for it, and then ends without it. The worker still counts until the function has returned: see
/// [`Vm::count_workers`](Vm::count_workers). If Luau finds earlier, when it collects garbage, that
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
enum Failure {
    /// Anything but a table, which shows as what it is.
    Value(Copied),
    Shown {
        /// Nothing if the error cannot be copied.
        table: Option<Box<Copied>>,
        /// How it shows, which a script can decide.
        text: Copied,
    },
    /// By Rust, and short, as those are too that end a worker after its start. For what the host says, see [`Failure::copy_host_error`].
    Said(String),
}

impl<T: Into<String>> From<T> for Failure {
    fn from(problem: T) -> Self {
        Self::Said(problem.into())
    }
}

impl Failure {
    /// For an error of the host, which can be of any size.
    fn copy_host_error(error: &Error, budget: &Arc<Budget>) -> Self {
        Copied::of_text(error, budget).map_or_else(Self::from, Self::Value)
    }
}

/// The error that ended a worker. Empty while it runs, and if it ended without one.
type WorkerFailure = Arc<OnceLock<Error>>;

/// More would not fit on the stack of Luau's C functions, together with what the worker puts there.
const MAX_VALUES: c_int = 7000;

/// What the functions of a worker have in the VM of its caller, and each call. The worker can end when all of them are gone.
struct WorkerHandle {
    queue: Arc<Queue<Request>>,
    failure: WorkerFailure,
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.queue.close();
    }
}

/// What a script needs for its workers.
pub(crate) struct Workers {
    /// Makes the VM of each.
    new_vm: NewVm,
    /// Shared with all of them, and with those that they start.
    pub scope: Arc<Scope>,
    /// Nothing before the script starts its first worker.
    failures: Option<Failures>,
}

/// Where the workers of a script tell of the errors that end them. One for all, so a script that starts them in a loop, and never waits, fills no
/// memory with what watches them.
#[derive(Clone)]
struct Failures {
    /// Known before a caller of the worker hears of it, so that a script that ends then has failed too.
    first: WorkerFailure,
    /// Ends the script with what comes in here, as soon as that waits.
    sender: UnboundedSender<Error>,
}

/// How long a script waits at its end for workers that it has stopped. Luau code ends at once. But nothing can stop a function of Rust that
/// blocks, such as one that sleeps or reads. The thread of that ends when it returns, or with the program.
const LONGEST_END: Duration = Duration::from_secs(5);

impl Workers {
    /// For the next scripts.
    pub fn change(&mut self, new_vm: NewVm, limits: WorkerLimits) {
        self.new_vm = new_vm;
        self.scope.set_limits(limits);
    }

    pub fn new(new_vm: NewVm, limits: WorkerLimits) -> Self {
        Self {
            new_vm,
            scope: Scope::new(limits),
            failures: None,
        }
    }

    /// Stops them, for a script that has ended. That is this worker, or the one that all belong to.
    pub fn end(&mut self, script: Option<WorkerId>) -> End {
        let failures = self.failures.take();
        let failure = failures.and_then(|failures| failures.first.get().cloned());
        let scope = match script {
            // Its script waits for all.
            Some(worker) => {
                self.scope.stop_below(worker);
                None
            }
            None => {
                self.scope.stop_all();
                Some(self.scope.clone())
            }
        };
        End { failure, scope }
    }
}

#[must_use = "the script has to wait for its workers"]
pub(crate) struct End {
    /// The first error of those that had ended by themselves.
    failure: Option<Error>,
    /// If there is one to wait for.
    scope: Option<Arc<Scope>>,
}

impl End {
    /// Not longer than [`LONGEST_END`].
    pub fn wait(self) -> Result<(), Error> {
        if let Some(scope) = self.scope {
            scope.wait_at_end(LONGEST_END);
        }
        self.failure.map_or(Ok(()), Err)
    }
}

unsafe extern "C-unwind" fn create(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values. Each index is of something pushed here.
    abort_on_panic(|| unsafe {
        luaL_checklstring(l, 1, ptr::null_mut());
        lua_settop(l, 1);
        let (handle, names) = match start_worker(l) {
            Ok(worker) => worker,
            Err(Failure::Said(problem)) => raise(l, &problem),
            Err(Failure::Value(text) | Failure::Shown { text, .. }) => {
                luaL_where(l, 1);
                text.push(l);
                lua_concat(l, 2);
                lua_error(l)
            }
        };
        lua_settop(l, 0);
        names.push(l);
        let count = lua_objlen(l, 1);
        lua_createtable(l, 0, count);
        push_worker_handle(l, handle);
        for place in 1..=count {
            // `State::function_name` takes the name from the first upvalue, as for all functions.
            lua_rawgeti(l, 1, place);
            lua_pushvalue(l, -1);
            lua_pushvalue(l, 3);
            lua_pushnumber(l, place.into());
            lua_pushcclosurek(
                l,
                Some(call),
                c"worker".as_ptr(),
                3,
                Some(finish_with_arguments),
            );
            lua_rawset(l, 2);
        }
        lua_settop(l, 2);
        1
    })
}

/// # Safety
/// `l` must be running a call with the path of the module, and nothing else.
unsafe fn start_worker(l: *mut lua_State) -> Result<(Arc<WorkerHandle>, Copied), Failure> {
    // SAFETY: as above.
    unsafe {
        let (new_vm, scope) = with_tasks(l, |tasks| {
            let workers = tasks.workers.as_ref();
            workers.map(|workers| (workers.new_vm.clone(), workers.scope.clone()))
        })
        .ok_or("this program has no workers")?;
        // Lute's words, for a call that no script makes itself, as in `pcall(vm.create, path)`.
        let mut script_room = scope.copy_budget.room();
        let script = script_of_caller(l, &mut script_room)?.ok_or(
            "Failed to spawn, target module error: require is not supported in this context\nstacktrace:\n",
        )?;
        let path = read(l, 1, "paths")?;
        let slot = admit(l, &scope)?;
        let id = slot.0.id;
        let failures = with_tasks(l, failures_of).map_err(|error| cannot_wait(&error))?;
        let origin = Origin {
            script,
            _script_room: script_room,
            path,
            has_failed_task: with_tasks(l, |tasks| tasks.has_failed_task.clone()),
        };
        let Started { handle, names } = spawn_worker(new_vm, origin, failures, slot)?;
        let (serving, limiter) =
            with_tasks(l, |tasks| (tasks.serving.clone(), tasks.limiter.clone()));
        let must_end = || {
            limiter.is_too_late() || serving.as_ref().is_some_and(|serving| serving.is_stopped())
        };
        let names = wait_until_ready(&names, must_end).inspect_err(|_| {
            // Its module can have started tasks before it was refused.
            let stopped = scope.stop(id);
            scope.wait_for(&stopped, LONGEST_END);
        })?;
        Ok((handle, names))
    }
}

/// # Safety
/// `l` must be running a call.
unsafe fn admit(l: *mut lua_State, scope: &Arc<Scope>) -> Result<Slot, String> {
    /// For those that Luau has just found that nothing can call. One that is busy with a cancelled call takes longer, and this does not wait for it.
    const LONGEST_WAIT: Duration = Duration::from_millis(100);

    // SAFETY: as above.
    unsafe {
        let parent = with_tasks(l, |tasks| {
            tasks.serving.as_ref().map(|serving| serving.worker_id())
        });
        let admitted = scope.admit(parent).or_else(|refused| {
            if refused == Refused::TooMany {
                // Luau may not have found yet that nothing can call some of them.
                collect(l);
                scope.wait_for_room(LONGEST_WAIT);
                return scope.admit(parent);
            }
            Err(refused)
        });
        admitted.map_err(|refused| match refused {
            Refused::Stopped => stop::STOPPED.into(),
            Refused::TooMany => format!(
                "a script and its workers can have {} workers at once",
                scope.most_workers()
            ),
        })
    }
}

fn failures_of(tasks: &mut Tasks) -> io::Result<Failures> {
    let workers = tasks.workers.as_mut();
    let workers = workers.ok_or(io::ErrorKind::Unsupported)?;
    if let Some(failures) = &workers.failures {
        return Ok(failures.clone());
    }
    let (sender, mut received) = unbounded_channel();
    tasks
        .schedule
        .watch(async move { received.recv().await.map_or(Ok(()), Err) })?;
    let first = WorkerFailure::default();
    Ok(workers.failures.insert(Failures { first, sender }).clone())
}

struct Started {
    handle: Arc<WorkerHandle>,
    /// What comes in when the worker is ready, in a list, or why it cannot start.
    names: mpsc::Receiver<Reply>,
}

fn spawn_worker(
    new_vm: NewVm,
    origin: Origin,
    failures: Failures,
    slot: Slot,
) -> Result<Started, String> {
    /// For a thread that only waits.
    const SMALL_STACK: usize = 128 << 10;

    let cannot_start = |error| format!("cannot start a thread: {error}");
    let failure = WorkerFailure::default();
    let queue = Arc::new(Queue::new());
    let (ready, names) = mpsc::channel();
    let member = slot.0.clone();
    // Only who waits for a thread knows when it has ended for good, with all that is local to it. The script cannot: that can take for ever.
    let (handle_sender, handle_receiver) = mpsc::channel::<JoinHandle<()>>();
    thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || {
            if let Ok(worker_thread) = handle_receiver.recv() {
                // Rust has shown the panic already, if there was one.
                drop_quietly(worker_thread.join());
            }
            drop(slot);
        })
        .map_err(cannot_start)?;
    let serving = {
        let (queue, own_failure) = (queue.clone(), failure.clone());
        let first_failure = failures.first.clone();
        move || Serving::new(queue, ready, own_failure, first_failure, member)
    };
    let serve_and_report = move || {
        if let Err(error) = serve(&new_vm, origin, serving()) {
            // It fails if the script has ended already.
            let _ = failures.sender.send(error);
        }
    };
    let worker_thread = thread::Builder::new()
        .stack_size(Vm::STACK_SIZE)
        .spawn(serve_and_report)
        .map_err(cannot_start)?;
    // It waits for this, or until `handle_sender` is gone without one.
    let _ = handle_sender.send(worker_thread);
    Ok(Started {
        handle: Arc::new(WorkerHandle { queue, failure }),
        names,
    })
}

/// Holds up the script, unless that must end.
fn wait_until_ready(names: &mpsc::Receiver<Reply>, must_end: impl Fn() -> bool) -> Reply {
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
    /// What that has of the budget. A worker keeps both, because its script goes by this name.
    _script_room: Room,
    path: Copied,
    /// That of the script.
    has_failed_task: Arc<AtomicBool>,
}

/// That of the script that this VM belongs to. A worker has it also if its own VM can have no workers.
///
/// # Safety
/// `l` must be running a call in a VM with workers, or in that of one.
unsafe fn copy_budget(l: *mut lua_State) -> Arc<Budget> {
    // SAFETY: as above.
    unsafe {
        with_tasks(l, |tasks| {
            let of_workers = tasks.workers.as_ref();
            let of_workers = of_workers.map(|workers| &workers.scope.copy_budget);
            let of_script = tasks.serving.as_ref().map(|serving| serving.copy_budget());
            let budget = of_script.or(of_workers);
            budget.expect("this has or is a worker").clone()
        })
    }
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
        Copied::read(l, first, &copy_budget(l))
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
        let request = Request {
            function: luaL_checknumber(l, FIRST_UPVALUE - 2) as usize,
            arguments,
            reply,
        };
        // If the worker has ended, this drops the request, and so there is no answer.
        let place = handle.queue.add(request);
        wait_for_call(
            l,
            Box::pin(async move {
                // Dropped with this call, so a cancelled one never runs unless it has begun.
                let _place = place;
                let Ok(reply) = answer.await else {
                    let failure = handle.failure.get().map(String::as_str);
                    let reason = failure.unwrap_or("nothing in the worker goes on with this call");
                    return finish_with_reply(Err(Failure::Said(reason.into())));
                };
                finish_with_reply(reply)
            }),
        )
    }
}

/// Gives the caller its answer. The copies are there until then.
fn finish_with_reply(reply: Reply) -> Finish {
    Box::new(move |state| match reply {
        Ok(results) if state.argument_count() + results.count() > MAX_VALUES => state.raise(
            &format!("a call of a worker has room for {MAX_VALUES} arguments and results together"),
        ),
        Ok(results) => state.return_after_arguments(&results),
        Err(Failure::Value(value)) => state.raise_copy(&value),
        Err(Failure::Shown { table, text }) => state.raise_shown(table.as_deref(), &text),
        Err(Failure::Said(problem)) => state.raise_text(&problem),
    })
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
unsafe fn script_of_caller(l: *mut lua_State, room: &mut Room) -> Result<Option<CString>, Full> {
    let mut info = mem::MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. Luau fills in the two fields read here, whose texts end with a zero and are copied at once.
    unsafe {
        if lua_getinfo(l, 1, c"s".as_ptr(), info.as_mut_ptr()) == 0 {
            return Ok(None);
        }
        let info = info.as_ptr();
        if CStr::from_ptr((*info).what) == c"C" {
            return Ok(None);
        }
        let name = CStr::from_ptr((*info).source);
        room.grow(name.count_bytes() + 1)?;
        Ok(Some(name.to_owned()))
    }
}

#[cfg(test)]
mod tests;
