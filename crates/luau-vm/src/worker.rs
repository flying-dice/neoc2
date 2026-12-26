//! Workers: a script calls the functions of a module that runs in a VM of its own, on a thread of its own, so that both can
//! use a core.
//!
//! The two sides share no memory of Luau. A [`Request`] goes one way and a [`Reply`] the other, each with a copy of the values. The
//! worker's side is a script too, `worker.luau`, which waits for requests as any script waits for something.

use std::{
    ffi::{CStr, c_int, c_void},
    future::poll_fn,
    io, mem,
    pin::{Pin, pin},
    ptr,
    sync::Arc,
    task::Poll,
    thread::{self, JoinHandle},
    time::Duration,
};

use luau_sys::*;
use tokio::{
    sync::oneshot::{self, error::RecvError},
    time::timeout_at,
};

use crate::{
    budget::Budget,
    copied::{Copied, Failure, MAX_VALUES},
    limits::collect,
    run_end::{MUST_END, NotDone, Reason, RunEnd, block_on},
    schedule::Finish,
    state::{NativeFunction, Returned, State, abort_on_panic, raise_failure_with_place},
    tasks::{check_can_wait, finish_with_arguments, wait_for_call, with_tasks},
    typed::drop_quietly,
    vm::{Error, Offer, Vm},
};
use message::{Reply, Request, ScriptName, Start};
use queue::Queue;
use scope::{Refused, Scope, Slot};
use serving::serve;

pub(crate) use outcome::Outcome;
pub use scope::WorkerLimits;
pub(crate) use serving::Serving;

mod message;
mod outcome;
mod queue;
mod scope;
mod serving;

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
/// A worker ends with the script that started it, whatever it is doing. Only a function of Rust, or one of Luau that takes long, cannot be stopped.
/// The script waits 5 seconds for all of these together, and then ends without them. Each still counts until its thread has ended: see
/// [`Vm::count_workers`](Vm::count_workers). If Luau finds earlier, when it collects garbage, that
/// nothing can call the worker any more, it ends once it has nothing left to do. An error in a call is one for the caller. One in
/// another task of the worker is [reported](Vm::report_failed_tasks) by its VM, and the script has failed when it ends. An error that ends a worker
/// which has started, such as that of a limit of its VM, ends the script too, which cannot catch that. If a worker cannot start, that is only an error of `create`.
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

/// What the functions of a worker have in the VM of its caller. While a call waits, its function is on the stack and keeps this. The worker can
/// end when it is gone.
struct WorkerHandle {
    queue: Arc<Queue<Request>>,
    end: RunEnd,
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
        }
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
unsafe fn start_worker(l: *mut lua_State) -> Result<(WorkerHandle, Copied), Failure> {
    // SAFETY: as above.
    unsafe {
        let (new_vm, scope) = with_tasks(l, |tasks| {
            let workers = tasks.workers.as_ref();
            workers.map(|workers| (workers.new_vm.clone(), workers.scope.clone()))
        })
        .ok_or(Failure::Fixed("this program has no workers"))?;
        let budget = &scope.copy_budget;
        let (end, outcome) = with_tasks(l, |tasks| (tasks.end.clone(), tasks.outcome.clone()));
        // First, because this can find workers that nothing can call, and what these have of the budget.
        let slot = end.accept(admit(l, &scope, &end));
        let slot = slot.ok_or(Failure::Fixed(MUST_END))??;
        let end_of_worker = slot.end.clone();
        let start = Start {
            script: script_of_caller(l, budget)?,
            path: Copied::read(l, 1, budget)?,
            outcome,
        };
        let Started { handle, mut names } = spawn_worker(new_vm, start, slot, scope.clone())
            .map_err(|error| {
                Failure::of_text(&format!("cannot start a thread: {error}"), budget)
            })?;
        let mut reply = end.wait(reply_or_end(&mut names, &end_of_worker));
        if let Some(None) = reply {
            reply = match end.wait_until(end_of_worker.end_of_cleanup(), names) {
                Ok(names) => Some(Some(names)),
                Err(NotDone::TimeIsUp) => Some(None),
                Err(NotDone::RunIsOver) => None,
            };
        }
        let failure = match reply {
            Some(Some(Ok(Ok(names)))) => return Ok((handle, names)),
            Some(Some(Ok(Err(failure)))) => failure,
            Some(Some(Err(_))) => Failure::Fixed("the worker ended before it was ready"),
            Some(None) => Failure::Fixed(HELD_UP),
            None => Failure::Fixed(MUST_END),
        };
        Err(clean_up_refused(&scope, &end, &end_of_worker, failure))
    }
}

/// Of a worker that is over, but in something that nothing can stop. So it cannot tell itself what ended it, such as its limit.
const HELD_UP: &str = "a worker had to end, but it is in a function that does not return";

/// What a worker replies, or nothing if it is over first. It then has the time of its cleanup to reply why. Nobody waits for longer.
async fn reply_or_end(
    mut reply: &mut oneshot::Receiver<Reply>,
    worker: &RunEnd,
) -> Option<Result<Reply, RecvError>> {
    let mut over = pin!(worker.over());
    poll_fn(|context| match Pin::new(&mut reply).poll(context) {
        Poll::Ready(reply) => Poll::Ready(Some(reply)),
        Poll::Pending => over.as_mut().poll(context).map(|()| None),
    })
    .await
}

/// Ends a worker that could not start, and waits for what its module has begun before that: tasks, and workers of its own. Returns what to raise.
fn clean_up_refused(scope: &Scope, end: &RunEnd, of_worker: &RunEnd, failure: Failure) -> Failure {
    of_worker.end();
    // If the run is over, the end of the script waits for all of its workers together.
    scope.wait_for_cleanup(of_worker, Some(end));
    end.accept(failure).unwrap_or(Failure::Fixed(MUST_END))
}

/// # Safety
/// `l` must be running a call.
unsafe fn admit(l: *mut lua_State, scope: &Arc<Scope>, end: &RunEnd) -> Result<Slot, Failure> {
    /// For those that Luau has just found that nothing can call. One that is busy with a cancelled call takes longer, and this does not wait for it.
    const LONGEST_WAIT: Duration = Duration::from_millis(100);

    // SAFETY: as above.
    unsafe {
        let admitted = scope.admit(end).or_else(|refused| {
            // Where there can be none, no other makes room.
            if refused == Refused::TooMany && scope.max_workers() > 0 {
                // Luau may not have found yet that nothing can call some of them.
                collect(l);
                // Without room, this says why.
                let _: Result<(), NotDone> = scope.wait_for_room(end, LONGEST_WAIT);
                return scope.admit(end);
            }
            Err(refused)
        });
        admitted.map_err(|refused| match refused {
            Refused::Stopped => Failure::Fixed(MUST_END),
            Refused::TooMany => {
                let most = scope.max_workers();
                let problem = format!("a script and its workers can have {most} workers at once");
                Failure::of_text(&problem, &scope.copy_budget)
            }
        })
    }
}

struct Started {
    handle: WorkerHandle,
    /// What comes in when the worker is ready, in a list, or why it cannot start.
    names: oneshot::Receiver<Reply>,
}

fn spawn_worker(new_vm: NewVm, start: Start, slot: Slot, scope: Arc<Scope>) -> io::Result<Started> {
    /// For a thread that only waits.
    const SMALL_STACK: usize = 128 << 10;

    let queue = Arc::new(Queue::new());
    let (ready, names) = oneshot::channel();
    let end = slot.end.clone();
    let end_of_handle = end.clone();
    // Only who waits for a thread knows when it has ended for good, with all that is local to it. The script cannot: that can take for ever.
    let (thread_sender, thread_receiver) = oneshot::channel::<JoinHandle<()>>();
    thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || {
            if let Some(Ok(worker_thread)) = block_on(None, thread_receiver) {
                // Rust has shown the panic already, if there was one.
                drop_quietly(worker_thread.join());
            }
            drop(slot);
        })?;
    let serving = {
        let queue = queue.clone();
        let outcome = start.outcome.clone();
        let copy_budget = scope.copy_budget.clone();
        move || Serving::new(queue, ready, end, outcome, copy_budget)
    };
    let worker_thread = thread::Builder::new()
        .stack_size(Vm::STACK_SIZE)
        .spawn(move || {
            serve(&new_vm, start, serving(), scope);
        })?;
    // It waits for this, or until `thread_sender` is gone without one.
    let _ = thread_sender.send(worker_thread);
    Ok(Started {
        handle: WorkerHandle {
            queue,
            end: end_of_handle,
        },
        names,
    })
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
            let of_script = tasks.serving.as_ref().map(|serving| &serving.copy_budget);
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
        let handle = &*lua_touserdata(l, HANDLE_UPVALUE).cast::<WorkerHandle>();
        let (reply, mut answer) = oneshot::channel();
        let request = Request {
            function: luaL_checknumber(l, PLACE_UPVALUE) as usize,
            arguments,
            reply,
        };
        // If the worker has ended, this drops the request, and so there is no answer.
        let place_in_queue = handle.queue.add(request);
        let worker = handle.end.clone();
        wait_for_call(
            l,
            Box::pin(async move {
                // Dropped with this call, so a cancelled one never runs unless it has begun.
                let _place = place_in_queue;
                let mut reply = reply_or_end(&mut answer, &worker).await;
                if let (None, Some(last)) = (&reply, worker.end_of_cleanup()) {
                    reply = timeout_at(last.into(), answer).await.ok();
                }
                let finish: Finish = Box::new(move |state| match reply {
                    Some(Ok(reply)) => finish_with_reply(state, &reply),
                    None if worker.reason() == Some(Reason::Limit) => {
                        let outcome = with_tasks(state.0, |tasks| tasks.outcome.clone());
                        outcome.worker_failed(Failure::Fixed(HELD_UP).into());
                        state.raise(HELD_UP)
                    }
                    None | Some(Err(_)) => {
                        const FORGOTTEN: Failure =
                            Failure::Fixed("nothing in the worker goes on with this call");
                        // The error of any worker ends the script, so there is only the first one to tell of.
                        let outcome = with_tasks(state.0, |tasks| tasks.outcome.clone());
                        let failure = outcome.worker_failure().cloned();
                        drop(outcome);
                        state.raise_failure(failure.as_deref().unwrap_or(&FORGOTTEN))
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
unsafe fn push_worker_handle(l: *mut lua_State, handle: WorkerHandle) {
    unsafe extern "C-unwind" fn drop_worker_handle(_: *mut lua_State, handle: *mut c_void) {
        // SAFETY: Luau calls this once, for what is written below.
        abort_on_panic(|| unsafe { handle.cast::<WorkerHandle>().drop_in_place() });
    }
    const { assert!(align_of::<WorkerHandle>() <= 8, "Luau aligns to 8 bytes") };
    // SAFETY: as above, and Luau gives it as much memory as this needs.
    unsafe {
        let memory = lua_newuserdatadtor(l, size_of::<WorkerHandle>(), Some(drop_worker_handle));
        memory.cast::<WorkerHandle>().write(handle);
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
