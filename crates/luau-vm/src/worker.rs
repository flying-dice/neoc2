//! Workers: a script calls the functions of a module that runs in a VM of its own, on a thread of its own, so that both can
//! use a core.
//!
//! The two sides share no memory of Luau. A [`Request`] goes one way and a [`Reply`] the other, each with a copy of the values. The
//! worker's side is a script too, `worker.luau`, which waits for requests as any script waits for something.

use std::{
    ffi::{CStr, c_int, c_void},
    io, mem, ptr,
    sync::{Arc, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use luau_sys::*;
use tokio::sync::oneshot;

use crate::{
    budget::Budget,
    copied::{Copied, Failure, MAX_VALUES},
    limits::collect,
    schedule::Finish,
    state::{NativeFunction, Returned, State, abort_on_panic, raise_failure_with_place},
    tasks::{Tasks, cannot_wait, check_can_wait, finish_with_arguments, wait_for_call, with_tasks},
    typed::drop_quietly,
    vm::{Error, Offer, Vm},
};
use message::{Reply, Request, ScriptName, Start};
use queue::Queue;
use scope::{LONGEST_END, Refused, Scope, Slot};
use serving::serve;
use stop::{MUST_END, STOPPED};

pub(crate) use outcome::Outcome;
pub use scope::WorkerLimits;
pub(crate) use serving::Serving;

mod message;
mod outcome;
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
/// 5 seconds for all of these together, and then ends without them. Each still counts until its thread has ended: see
/// [`Vm::count_workers`](Vm::count_workers). If Luau finds earlier, when it collects garbage, that
/// nothing can call the worker any more, it ends once it has nothing left to do. An error in a call is one for the caller. One in
/// another task of the worker is [reported](Vm::report_failed_tasks) by its VM, and the script has failed when it ends. What ends a worker that has
/// started, such as a limit of its VM, ends the script too, which cannot catch that. If a worker cannot start, that is only an error of `create`.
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

/// What the functions of a worker have in the VM of its caller, and each call. The worker can end when all of them are gone.
struct WorkerHandle {
    queue: Arc<Queue<Request>>,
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
    /// Whether the script looks for errors that end its workers. It does so from its first worker on.
    is_watching: bool,
}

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
            is_watching: false,
        }
    }

    /// For a script that has ended. Unless it is a worker itself, it must [end](Scope::end) what this returns: this ends nothing.
    pub fn finish_run(&mut self) -> Arc<Scope> {
        self.is_watching = false;
        self.scope.clone()
    }
}

/// The upvalues of a function of a worker, in the order in which [`create`] pushes them. The first is its name.
const HANDLE_UPVALUE: c_int = FIRST_UPVALUE - 1;
const PLACE_UPVALUE: c_int = FIRST_UPVALUE - 2;

unsafe extern "C-unwind" fn create(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values. Each index is of something pushed here.
    abort_on_panic(|| unsafe {
        luaL_checklstring(l, 1, ptr::null_mut());
        lua_settop(l, 1);
        let (handle, names) = match start_worker(l) {
            Ok(worker) => worker,
            Err(failure) => raise_failure_with_place(l, &failure),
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
        .ok_or(Failure::Fixed("this program has no workers"))?;
        let budget = &scope.copy_budget;
        let script = script_of_caller(l, budget)?;
        let path = Copied::read(l, 1, budget)?;
        let slot = admit(l, &scope)?;
        let id = slot.0.id;
        watch_workers(l).map_err(|error| Failure::of_text(&cannot_wait(&error), budget))?;
        let start = Start {
            script,
            path,
            outcome: with_tasks(l, |tasks| tasks.outcome.clone()),
        };
        let Started { handle, names } = spawn_worker(new_vm, start, slot).map_err(|error| {
            Failure::of_text(&format!("cannot start a thread: {error}"), budget)
        })?;
        let must_end = || with_tasks(l, Tasks::must_end);
        let names = wait_until_ready(&names, must_end).inspect_err(|_| {
            // Its module can have started tasks before it was refused.
            let stopped = scope.stop(id);
            // Otherwise the end of the script waits for all of its workers together.
            if !must_end() {
                scope.wait_for(&stopped, LONGEST_END);
            }
        })?;
        Ok((handle, names))
    }
}

/// # Safety
/// `l` must be running a call.
unsafe fn admit(l: *mut lua_State, scope: &Arc<Scope>) -> Result<Slot, Failure> {
    /// For those that Luau has just found that nothing can call. One that is busy with a cancelled call takes longer, and this does not wait for it.
    const LONGEST_WAIT: Duration = Duration::from_millis(100);

    // SAFETY: as above.
    unsafe {
        let parent = with_tasks(l, |tasks| {
            tasks.serving.as_ref().map(|serving| serving.worker_id())
        });
        let admitted = scope.admit(parent).or_else(|refused| {
            // Where there can be none, no other makes room.
            if refused == Refused::TooMany && scope.max_workers() > 0 {
                // Luau may not have found yet that nothing can call some of them.
                collect(l);
                scope.wait_for_room(LONGEST_WAIT);
                return scope.admit(parent);
            }
            Err(refused)
        });
        admitted.map_err(|refused| match refused {
            Refused::Stopped => Failure::Fixed(STOPPED),
            Refused::TooMany => {
                let most = scope.max_workers();
                let problem = format!("a script and its workers can have {most} workers at once");
                Failure::of_text(&problem, &scope.copy_budget)
            }
        })
    }
}

/// Lets the error that ends a worker end the script. A worker leaves this to its script, also for those that it starts.
///
/// # Safety
/// `l` must be running a call.
unsafe fn watch_workers(l: *mut lua_State) -> io::Result<()> {
    // SAFETY: as above. `tasks::run` ends this with the script, when it calls `Outcome::detach`.
    unsafe {
        with_tasks(l, |tasks| {
            if let Some(workers) = &mut tasks.workers
                && tasks.serving.is_none()
                && !workers.is_watching
            {
                let outcome = tasks.outcome.clone();
                tasks
                    .schedule
                    .watch(async move { Err(outcome.wait_for_worker_failure().await) })?;
                tasks.outcome.attach(l);
                workers.is_watching = true;
            }
            Ok(())
        })
    }
}

struct Started {
    handle: Arc<WorkerHandle>,
    /// What comes in when the worker is ready, in a list, or why it cannot start.
    names: mpsc::Receiver<Reply>,
}

fn spawn_worker(new_vm: NewVm, start: Start, slot: Slot) -> io::Result<Started> {
    /// For a thread that only waits.
    const SMALL_STACK: usize = 128 << 10;

    let queue = Arc::new(Queue::new());
    let (ready, names) = mpsc::channel();
    let member = slot.0.clone();
    // Only who waits for a thread knows when it has ended for good, with all that is local to it. The script cannot: that can take for ever.
    let (thread_sender, thread_receiver) = mpsc::channel::<JoinHandle<()>>();
    thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || {
            if let Ok(worker_thread) = thread_receiver.recv() {
                // Rust has shown the panic already, if there was one.
                drop_quietly(worker_thread.join());
            }
            drop(slot);
        })?;
    let serving = {
        let queue = queue.clone();
        let outcome = start.outcome.clone();
        move || Serving::new(queue, ready, outcome, member)
    };
    let worker_thread = thread::Builder::new()
        .stack_size(Vm::STACK_SIZE)
        .spawn(move || {
            serve(&new_vm, start, serving());
        })?;
    // It waits for this, or until `thread_sender` is gone without one.
    let _ = thread_sender.send(worker_thread);
    Ok(Started {
        handle: Arc::new(WorkerHandle { queue }),
        names,
    })
}

/// Holds up the script until the worker is ready or cannot start, or until the script must end.
fn wait_until_ready(names: &mpsc::Receiver<Reply>, must_end: impl Fn() -> bool) -> Reply {
    loop {
        match names.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(Failure::Fixed("the worker ended before it was ready"));
            }
            Err(mpsc::RecvTimeoutError::Timeout) if must_end() => {
                return Err(Failure::Fixed(MUST_END));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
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

/// Copies the arguments or results from `first` on. `what` says which of them, for an error.
///
/// # Safety
/// `l` must be running a call.
unsafe fn read(l: *mut lua_State, first: c_int, what: &'static str) -> Reply {
    // SAFETY: as above.
    unsafe {
        if lua_gettop(l) - first + 1 > MAX_VALUES {
            return Err(Failure::TooMany(what));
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
        let arguments =
            read(l, 1, "arguments").unwrap_or_else(|failure| raise_failure_with_place(l, &failure));
        let handle = (*lua_touserdata(l, HANDLE_UPVALUE).cast::<Arc<WorkerHandle>>()).clone();
        let (reply, answer) = oneshot::channel();
        let request = Request {
            function: luaL_checknumber(l, PLACE_UPVALUE) as usize,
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
                let answer = answer.await;
                let finish: Finish = Box::new(move |state| match answer {
                    Ok(reply) => finish_with_reply(state, &reply),
                    Err(_) => {
                        const FORGOTTEN: Failure =
                            Failure::Fixed("nothing in the worker goes on with this call");
                        // The error of any worker ends the script, so there is only the first one to tell of.
                        let outcome = with_tasks(state.0, |tasks| tasks.outcome.clone());
                        state.raise_failure(
                            outcome
                                .worker_failure()
                                .map_or(&FORGOTTEN, |failure| failure),
                        )
                    }
                });
                finish
            }),
        )
    }
}

/// Gives the caller its answer.
fn finish_with_reply<'call>(state: State<'call>, reply: &Reply) -> Returned<'call> {
    match reply {
        Ok(results) if state.argument_count() + results.count() > MAX_VALUES => state.raise(
            &format!("a call of a worker has room for {MAX_VALUES} arguments and results together"),
        ),
        Ok(results) => state.return_after_arguments(results),
        Err(failure) => state.raise_failure(failure),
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

/// The name of the script or module that made the running call, as `require` finds it.
///
/// # Safety
/// `l` must be running a call.
unsafe fn script_of_caller(l: *mut lua_State, budget: &Arc<Budget>) -> Result<ScriptName, Failure> {
    /// Lute's words, for a call that no script makes itself, as in `pcall(vm.create, path)`.
    const NO_SCRIPT: Failure = Failure::Fixed(
        "Failed to spawn, target module error: require is not supported in this context\nstacktrace:\n",
    );

    let mut info = mem::MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. Luau fills in the two fields read here, whose texts end with a zero and are copied at once.
    unsafe {
        if lua_getinfo(l, 1, c"s".as_ptr(), info.as_mut_ptr()) == 0 {
            return Err(NO_SCRIPT);
        }
        let info = info.as_ptr();
        if CStr::from_ptr((*info).what) == c"C" {
            return Err(NO_SCRIPT);
        }
        Ok(ScriptName::new(CStr::from_ptr((*info).source), budget)?)
    }
}

#[cfg(test)]
mod tests;
