//! Workers: a script calls the functions of a module that runs in a VM of its own, on a thread of its own, so that both can use a core.
//!
//! The two sides share no memory of Luau. A [`Request`] goes one way and a [`Reply`] the other, each with a copy of the values. The
//! worker's side is a script too, `worker.luau`, which waits for requests as any script waits for something.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::{CStr, CString, c_int, c_void},
    future::poll_fn,
    mem,
    ptr::{self, NonNull},
    rc::Rc,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicPtr, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use luau_sys::*;
use tokio::sync::{
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    oneshot,
};

use crate::{
    copied::{Copied, Value},
    schedule::Finish,
    state::{NativeFunction, abort_on_panic, bytes_at, raise, raise_copy, set_function},
    tasks::{cannot_wait, check_can_wait, finish_wait_for_call, spawn, wait_for_call, with_tasks},
    vm::{Error, Offer, Vm},
};

pub(crate) type NewVm = Arc<dyn Fn() -> Result<Vm, Error> + Send + Sync>;

/// The function of Lute's `vm`, for a [`Module`](crate::Module) of a VM with [`Vm::add_workers`].
///
/// `create(path)` loads the module at `path`, as `require` would, but in a new VM on a new thread. It returns a table with a
/// function for each one that the module returns. A call of it waits for the one in the other VM, and others go on.
///
/// Arguments and results are copied: `nil`, booleans, numbers, `u64`, `i64`, texts, and tables of these, without their
/// metatables, and not frozen. Everything else, such as a function, is an error.
///
/// A worker ends with the script that started it, whatever it is doing. If Luau finds earlier, when it collects garbage, that
/// nothing can call the worker any more, it ends once it has nothing left to do. An error that nothing in it catches ends the
/// script too. An error in a call is one for the caller.
pub fn worker_functions() -> Vec<Offer> {
    vec![Offer::native(
        c"create",
        NativeFunction {
            call: create,
            resume: None,
        },
    )]
}

/// Luau's `print`, but each line is written in one piece, because workers print too.
pub(crate) const PRINT: (&CStr, NativeFunction) = (
    c"print",
    NativeFunction {
        call: print,
        resume: None,
    },
);

unsafe extern "C-unwind" fn print(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    unsafe {
        let mut line = Vec::new();
        let last = lua_gettop(l);
        for index in 1..=last {
            if index > 1 {
                line.push(b'\t');
            }
            luaL_tolstring(l, index, ptr::null_mut());
            line.extend_from_slice(bytes_at(l, -1));
            lua_settop(l, last);
        }
        line.push(b'\n');
        write_stdout(line.as_ptr().cast(), line.len());
    }
    0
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
    /// Nothing if it cannot be copied, or if it is only a text.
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

/// More would not fit on the stack of Luau's C functions, together with what the worker puts there.
const MAX_VALUES: c_int = 7000;

/// What the functions of a worker have in the VM of its caller. The worker can end when all of them are gone.
#[derive(Clone)]
struct Caller {
    requests: UnboundedSender<Request>,
    /// Why the worker has ended, if it has.
    end: Arc<OnceLock<Error>>,
}

/// The workers of a script.
#[derive(Default)]
pub(crate) struct Workers {
    running: Vec<Worker>,
    /// How many workers wait for each other to load, this one included.
    depth: usize,
    /// If the script is a worker itself.
    stop: Option<Arc<Stop>>,
}

struct Worker {
    thread: JoinHandle<()>,
    stop: Arc<Stop>,
    /// Wakes it if it waits. It ends when this is dropped.
    _alive: oneshot::Sender<()>,
    end: Arc<OnceLock<Error>>,
}

/// Ends the script of a VM from another thread, also if it never waits.
#[derive(Default)]
struct Stop {
    is_stopped: AtomicBool,
    /// Nothing before the VM is there and after it has gone.
    callbacks: Mutex<Option<Callbacks>>,
}

struct Callbacks(NonNull<lua_Callbacks>);

// SAFETY: only `Stop::stop` uses it on another thread, for the one field that Luau lets other threads set.
unsafe impl Send for Callbacks {}

const STOPPED: &str = "the script that started this worker has ended";

impl Stop {
    fn stop(&self) {
        let callbacks = self
            .callbacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.is_stopped.store(true, Ordering::Relaxed);
        if let Some(callbacks) = &*callbacks {
            // SAFETY: the VM is there for as long as the lock is held.
            unsafe { interrupt(callbacks.0.as_ptr()) };
        }
    }

    fn is_stopped(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }

    /// # Safety
    /// These must be of an open VM, or null. They must be replaced before it closes.
    unsafe fn set(&self, new: *mut lua_Callbacks) {
        let mut callbacks = self
            .callbacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *callbacks = NonNull::new(new).map(Callbacks);
        if self.is_stopped() && !new.is_null() {
            // SAFETY: as above.
            unsafe { interrupt(new) };
        }
    }
}

/// Makes Luau raise an error wherever the script is, and again if it catches that.
///
/// # Safety
/// The callbacks must be of an open VM.
unsafe fn interrupt(callbacks: *mut lua_Callbacks) {
    unsafe extern "C-unwind" fn raise_stopped(l: *mut lua_State, garbage_collection: c_int) {
        // An error must not come in the middle of that.
        if garbage_collection < 0 {
            // SAFETY: Luau calls this in a call of the script.
            unsafe {
                luaL_checkstack(l, 2, c"error".as_ptr());
                raise(l, STOPPED)
            }
        }
    }
    // SAFETY: as above. The script reads the field at the same time, so this writes it in one piece. An `Option` of a function is as
    // large as a pointer.
    unsafe {
        let field = (&raw mut (*callbacks).interrupt).cast::<*mut ()>();
        AtomicPtr::from_ptr(field).store(raise_stopped as *mut (), Ordering::Relaxed);
    }
}

impl Workers {
    /// Also forgets those that have ended, unless they failed.
    fn add(&mut self, worker: Worker) {
        self.running
            .retain(|worker| !worker.thread.is_finished() || worker.end.get().is_some());
        self.running.push(worker);
    }

    /// Ends them, and waits for that. Returns the first error of those that had ended by themselves.
    pub fn end(self) -> Result<(), Error> {
        let failure = self
            .running
            .iter()
            .find_map(|worker| worker.end.get().cloned());
        let threads: Vec<_> = self
            .running
            .into_iter()
            .map(|worker| {
                worker.stop.stop();
                worker.thread
            })
            .collect();
        for thread in threads {
            // It has nothing to say but a panic, which Rust has shown.
            let _ = thread.join();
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
        let (caller, names) = match start_worker(l, path) {
            Ok(worker) => worker,
            Err(Failure { value: None, text }) => raise(l, &String::from_utf8_lossy(&text)),
            Err(Failure { value, text }) => raise_copy(l, value.as_ref(), &text),
        };
        lua_settop(l, 0);
        lua_createtable(l, 0, names.len().try_into().unwrap_or(0));
        push_caller(l, caller);
        for (place, name) in names.iter().enumerate() {
            // `text_at` and the messages take the name from the first upvalue, as for all functions.
            lua_pushlstring(l, name.as_ptr().cast(), name.len());
            lua_pushvalue(l, -1);
            lua_pushvalue(l, 2);
            lua_pushnumber(l, (place + 1) as f64);
            lua_pushcclosurek(
                l,
                Some(call),
                c"worker".as_ptr(),
                3,
                Some(finish_wait_for_call),
            );
            lua_rawset(l, 1);
        }
        lua_settop(l, 1);
        1
    })
}

/// # Safety
/// `l` must be running a call.
unsafe fn start_worker(l: *mut lua_State, path: Vec<u8>) -> Result<(Caller, Names), Failure> {
    // SAFETY: as above.
    unsafe {
        let new_vm =
            with_tasks(l, |tasks| tasks.new_vm.clone()).ok_or("this program has no workers")?;
        let depth = with_tasks(l, |tasks| tasks.workers.depth) + 1;
        if depth > MAX_DEPTH {
            return Err("too many workers that start another one while they load".into());
        }
        let script = script_of_caller(l);
        let end = Arc::new(OnceLock::new());
        let stop = Arc::new(Stop::default());
        let (requests, received) = unbounded_channel();
        let (alive, is_alive) = oneshot::channel();
        let (ready, is_ready) = mpsc::channel();
        let (failed, has_failed) = oneshot::channel();
        with_tasks(l, |tasks| {
            tasks
                .schedule
                .watch(async move { has_failed.await.map_or(Ok(()), Err) })
        })
        .map_err(|error| cannot_wait(&error))?;

        let serve_and_report = {
            let stop = stop.clone();
            let end = end.clone();
            move || {
                let serving = Serving {
                    requests: RefCell::new(received),
                    replies: RefCell::default(),
                    last_call: Cell::new(0),
                    ready: Cell::new(Some(ready)),
                    end,
                };
                let place = Place {
                    script,
                    path,
                    depth,
                };
                if let Err(error) = serve(&new_vm, &place, serving, is_alive, &stop)
                    && !stop.is_stopped()
                {
                    // Who started this may have ended already.
                    let _ = failed.send(error);
                }
            }
        };
        let thread = thread::Builder::new()
            .stack_size(Vm::STACK_SIZE)
            .spawn(serve_and_report)
            .map_err(|error| format!("cannot start a thread: {error}"))?;
        let worker = Worker {
            thread,
            stop,
            _alive: alive,
            end: end.clone(),
        };
        let outer_stop = with_tasks(l, |tasks| {
            tasks.workers.add(worker);
            tasks.workers.stop.clone()
        });
        let names = wait_until_ready(&is_ready, outer_stop.as_deref())?;
        Ok((Caller { requests, end }, names))
    }
}

/// Holds up the script, unless that is a worker itself and gets stopped.
fn wait_until_ready(
    is_ready: &mpsc::Receiver<Result<Names, Failure>>,
    stop: Option<&Stop>,
) -> Result<Names, Failure> {
    loop {
        // Luau cannot interrupt this, so it looks for itself now and then.
        match is_ready.recv_timeout(Duration::from_millis(20)) {
            Ok(result) => return result,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("the worker ended before it was ready".into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) if stop.is_some_and(Stop::is_stopped) => {
                return Err(STOPPED.into());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Where a worker comes from.
struct Place {
    /// The name of the script that started it, from which its module is looked for.
    script: CString,
    path: Vec<u8>,
    depth: usize,
}

/// The worker's side of its calls.
pub(crate) struct Serving {
    requests: RefCell<UnboundedReceiver<Request>>,
    /// Those that wait for an answer, by the number of the call.
    replies: RefCell<HashMap<u64, oneshot::Sender<Reply>>>,
    last_call: Cell<u64>,
    /// For the names of the functions, once.
    ready: Cell<Option<Ready>>,
    end: Arc<OnceLock<Error>>,
}

/// Of the functions of a worker, in the order of their places.
type Names = Vec<Box<[u8]>>;
type Ready = mpsc::Sender<Result<Names, Failure>>;

impl Serving {
    fn ready(&self, result: Result<Names, Failure>) {
        if let Some(ready) = self.ready.take() {
            // It fails if the script was stopped while it waited for this.
            let _ = ready.send(result);
        }
    }

    /// The number of the call, the function, and the arguments. Nothing when nobody can call any more.
    async fn next(&self) -> Option<Copied> {
        let request = poll_fn(|context| self.requests.borrow_mut().poll_recv(context)).await?;
        let number = self.last_call.get() + 1;
        self.last_call.set(number);
        self.replies.borrow_mut().insert(number, request.reply);
        let mut values = request.arguments;
        let call = [number as f64, request.function as f64].map(Value::Number);
        values.values.splice(0..0, call);
        Some(values)
    }

    /// Does nothing if the call has its answer.
    fn reply(&self, call: f64, reply: Reply) {
        if let Some(sender) = self.replies.borrow_mut().remove(&(call as u64)) {
            // It fails if the caller was cancelled.
            let _ = sender.send(reply);
        }
    }
}

/// Runs a worker from its start to its end, on its own thread.
fn serve(
    new_vm: &NewVm,
    place: &Place,
    serving: Serving,
    is_alive: oneshot::Receiver<()>,
    stop: &Arc<Stop>,
) -> Result<(), Error> {
    let mut vm = match new_vm() {
        Ok(vm) => vm,
        Err(error) => {
            serving.ready(Err(error.into()));
            return Ok(());
        }
    };
    let serving = Rc::new(serving);
    let tasks = vm.tasks();
    tasks.serving = Some(serving.clone());
    tasks.workers.depth = place.depth;
    tasks.workers.stop = Some(stop.clone());
    let stopped = async {
        // Nothing is ever sent, so this is the end of the script that started this.
        let _ = is_alive.await;
        Err(STOPPED.into())
    };
    let watched = tasks
        .schedule
        .watch(stopped)
        .map_err(|error| cannot_wait(&error));
    // SAFETY: the VM is open, and stays so until this is replaced below. The functions are sound in any script of a worker.
    let result = watched.and_then(|()| unsafe {
        stop.set(vm.callbacks());
        let result = vm.run_with(&place.script, include_bytes!("worker.luau"), |l| {
            lua_pushlstring(l, place.path.as_ptr().cast(), place.path.len());
            lua_setfield(l, LUA_GLOBALSINDEX, c"path".as_ptr());
            for (name, call, resume) in FUNCTIONS {
                set_function(l, LUA_GLOBALSINDEX, name, NativeFunction { call, resume });
            }
        });
        stop.set(ptr::null_mut());
        result
    });
    if let Err(error) = &result {
        serving.ready(Err(error.clone().into()));
        // Before the VM drops the calls that have no answer yet, whose callers look for this.
        let _ = serving.end.set(error.clone());
    }
    result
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
        with_tasks(l, |tasks| tasks.workers.depth = 0);
        serving(l).ready(Ok(names));
    }
    0
}

unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with a text and maybe an error.
    unsafe { serving(l).ready(Err(failure_at(l, 1))) };
    0
}

unsafe extern "C-unwind" fn next_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    unsafe {
        let serving = serving(l);
        wait_for_call(
            l,
            Box::pin(async move {
                let call = serving.next().await;
                let finish: Finish = Box::new(move |state| match call {
                    Some(call) => state.return_copy(&call),
                    None => state.return_nothing(),
                });
                finish
            }),
        )
    }
}

unsafe extern "C-unwind" fn answer(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with the number of the call and the results.
    unsafe {
        let results = read(l, 2, "results").map_err(Failure::from);
        serving(l).reply(luaL_checknumber(l, 1), results);
    }
    0
}

unsafe extern "C-unwind" fn fail(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, with the number of the call, a text, and maybe an error.
    unsafe { serving(l).reply(luaL_checknumber(l, 1), Err(failure_at(l, 2))) };
    0
}

/// The text at this index, and the error behind it that shows as that, if there is one and it can be copied.
///
/// # Safety
/// `l` must be running a call.
unsafe fn failure_at(l: *mut lua_State, index: c_int) -> Failure {
    // SAFETY: as above. It is a text once this has checked it.
    unsafe {
        luaL_checklstring(l, index, ptr::null_mut());
        let has_value = lua_gettop(l) > index;
        Failure {
            value: has_value.then(|| Copied::read(l, index + 1).ok()).flatten(),
            text: bytes_at(l, index).to_vec(),
        }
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
        Copied::read(l, first)
    }
}

/// A function of a worker, for the script that started it. Its upvalues are its name, a [`Caller`], and its place.
unsafe extern "C-unwind" fn call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, and `create` made the upvalues.
    unsafe {
        // Before the worker gets something to do.
        check_can_wait(l);
        let arguments = read(l, 1, "arguments").unwrap_or_else(|problem| raise(l, &problem));
        let caller = (*lua_touserdata(l, FIRST_UPVALUE - 1).cast::<Caller>()).clone();
        let (reply, answer) = oneshot::channel();
        // It fails if the worker has ended, and so does the answer then.
        let _ = caller.requests.send(Request {
            function: luaL_checknumber(l, FIRST_UPVALUE - 2) as usize,
            arguments,
            reply,
        });
        wait_for_call(
            l,
            Box::pin(async move {
                let answer = answer.await.unwrap_or_else(|_| {
                    let end = caller.end.get().map_or("the worker has ended", |end| end);
                    Err(end.into())
                });
                let finish: Finish = Box::new(move |state| match answer {
                    Ok(results) => state.return_copy(&results),
                    Err(Failure { value, text }) => state.raise_copy(value.as_ref(), &text),
                });
                finish
            }),
        )
    }
}

/// # Safety
/// `l` must be running a call, with room for one value.
unsafe fn push_caller(l: *mut lua_State, caller: Caller) {
    unsafe extern "C-unwind" fn drop_caller(_: *mut lua_State, caller: *mut c_void) {
        // SAFETY: Luau calls this once, for what is written below.
        abort_on_panic(|| unsafe { caller.cast::<Caller>().drop_in_place() });
    }
    const { assert!(align_of::<Caller>() <= 8, "Luau aligns to 8 bytes") };
    // SAFETY: as above, and Luau gives it as much memory as this needs.
    unsafe {
        let memory = lua_newuserdatadtor(l, size_of::<Caller>(), Some(drop_caller));
        memory.cast::<Caller>().write(caller);
    }
}

/// The name of the script or module that made the running call, as `require` finds it.
///
/// # Safety
/// `l` must be running a call.
unsafe fn script_of_caller(l: *mut lua_State) -> CString {
    let mut place = mem::MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. Luau fills in the two fields read here, whose texts end with a zero and are copied at once.
    unsafe {
        let mut level = 1;
        while lua_getinfo(l, level, c"s".as_ptr(), place.as_mut_ptr()) != 0 {
            let place = place.as_ptr();
            // Such as `pcall`.
            if CStr::from_ptr((*place).what) != c"C" {
                return CStr::from_ptr((*place).source).to_owned();
            }
            level += 1;
        }
    }
    c"=worker".to_owned()
}

#[cfg(test)]
mod tests;
