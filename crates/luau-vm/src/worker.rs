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
    time::{Duration, Instant},
};

use luau_sys::*;
use tokio::sync::{
    mpsc::{UnboundedSender, unbounded_channel},
    oneshot,
};

use crate::{
    copied::Copied,
    schedule::Finish,
    state::{NativeFunction, abort_on_panic, bytes_at, raise},
    tasks::{Tasks, cannot_wait, check_can_wait, finish_with_arguments, wait_for_call, with_tasks},
    typed::drop_panic,
    vm::{Error, Offer, Vm},
};
use budget::{Full, Room};
use queue::Queue;
use serving::serve;
use stop::Stop;

pub(crate) use serving::Serving;

mod budget;
mod queue;
mod serving;
mod stop;

pub(crate) type NewVm = Arc<dyn Fn() -> Result<Vm, Error> + Send + Sync>;

/// The function of Lute's `vm`, for a [`Module`](crate::Module) of a VM with [`Vm::add_workers`].
///
/// `create(path)` loads the module at `path`, as `require` would, but in a new VM on a new thread. It holds up all tasks of the
/// script until then. It returns a table with a function for each one that the module returns, under its name. A call of it waits for the one in
/// the other VM, and others go on. As in Lute, it returns its arguments, which are the same values as before, and then the results. All of them
/// together can be up to 7,000 values. A table can hold more. If a worker is busy, the calls that wait for it can have arguments of 1 GB
/// together, and another one is an error, but one call alone can have more. The same goes for results that the script has not taken yet, because
/// it is busy itself.
///
/// Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these, without their
/// metatables, and not frozen. Everything else, such as a function, is an error.
///
/// A worker ends with the script that started it, whatever it is doing. Only a function of Rust that blocks cannot be stopped: the script waits
/// 5 seconds for it, and then ends without it. If Luau finds earlier, when it collects garbage, that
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

struct Reply {
    result: Result<Copied, Failure>,
    /// What this has of the budget for replies. Nothing if it only says that there was none.
    room: Option<Room>,
}

/// An error on its way to another VM.
struct Failure {
    /// What a script raised, if it can be copied. Nothing for a message that comes from Rust.
    value: Option<Copied>,
    text: Vec<u8>,
}

impl Failure {
    fn bytes(&self) -> usize {
        self.text.len() + self.value.as_ref().map_or(0, Copied::bytes)
    }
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

/// What the arguments of all calls that a worker has not begun can have, unless there is only one. The same goes for the results of a worker that
/// the script has not taken yet. They are copies, which Luau does not count as memory of the script.
const MOST_BYTES: usize = 1 << 30;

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

struct WorkerThread {
    thread: JoinHandle<()>,
    /// Nothing comes in, but the thread has the other end until it ends.
    ended: mpsc::Receiver<()>,
}

impl WorkerThread {
    /// Waits for its end, but leaves it alone if it is not there in time. Returns whether it was.
    fn join(self, last: Instant) -> bool {
        let time_left = last.saturating_duration_since(Instant::now());
        if self.ended.recv_timeout(time_left) == Err(mpsc::RecvTimeoutError::Timeout) {
            return false;
        }
        // Rust has shown the panic already, if there was one.
        if let Err(panic) = self.thread.join() {
            drop_panic(panic);
        }
        true
    }
}

/// How long a script waits at its end for workers that it has stopped. Luau code ends at once. But nothing can stop a function of Rust that
/// blocks, such as one that sleeps or reads. The thread of that ends when it returns, or with the program.
const LONGEST_END: Duration = Duration::from_secs(5);

struct Worker {
    thread: WorkerThread,
    stop: Arc<Stop>,
    /// Wakes it if it waits. It ends when this is dropped.
    _alive: oneshot::Sender<()>,
    end_reason: EndReason,
}

impl Worker {
    /// Stops it, whatever it is doing. Its thread is there until it notices.
    fn stop(self) -> WorkerThread {
        self.stop.stop();
        self.thread
    }
}

impl Workers {
    /// Also forgets those that have ended, unless they failed.
    fn add(&mut self, worker: Worker) {
        self.running.retain(|worker| {
            !worker.thread.thread.is_finished() || worker.end_reason.get().is_some()
        });
        self.running.push(worker);
    }

    /// Ends them, and waits for that, but not longer than [`LONGEST_END`]. Returns the first error of those that had ended by themselves.
    pub fn end(self) -> Result<(), Error> {
        let failure = self
            .running
            .iter()
            .find_map(|worker| worker.end_reason.get().cloned());
        let threads: Vec<_> = self.running.into_iter().map(Worker::stop).collect();
        let last = Instant::now() + LONGEST_END;
        for thread in threads {
            thread.join(last);
        }
        failure.map_or(Ok(()), Err)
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
                worker.stop().join(Instant::now() + LONGEST_END);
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
    let queue = Arc::new(Queue::new(MOST_BYTES));
    let (alive, starter) = oneshot::channel();
    let (ready, names) = mpsc::channel();
    let (running, ended) = mpsc::channel();
    let serve_and_report = {
        let stop = stop.clone();
        let end_reason = end_reason.clone();
        let queue = queue.clone();
        move || {
            // Dropped last.
            let _running = running;
            let serving = Serving::new(queue, ready, end_reason);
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
            thread: WorkerThread { thread, ended },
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

/// Of the functions of a worker, in the order of their places.
type Names = Vec<Box<[u8]>>;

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
                &format!("the calls that this worker has not begun already have arguments of {} GB: wait for some of them first", MOST_BYTES >> 30),
            )
        });
        wait_for_call(
            l,
            Box::pin(async move {
                // Dropped with this call, so a cancelled one never runs unless it has begun.
                let _place = place;
                let reply = answer.await.unwrap_or_else(|_| {
                    let reason = handle
                        .end_reason
                        .get()
                        .map_or("nothing in the worker goes on with this call", |error| {
                            error
                        });
                    Reply {
                        result: Err(reason.into()),
                        room: None,
                    }
                });
                let finish: Finish = Box::new(move |state| {
                    let _room = reply.room;
                    match reply.result {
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
