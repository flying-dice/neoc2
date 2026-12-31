//! Lute's `vm.create`: a script calls the functions of a module that runs in a VM of its own, on a thread of its own.
//!
//! The two VMs share no memory of Luau. A [`Request`] goes one way and its answer the other, with copies of the values. The other VM runs a script
//! too, `child.luau`, which waits for requests as any script waits for something.
//!
//! A call goes through these states. "Stops" is when the script or VM of the caller ends before the answer, which only `exit`, a panic there, a lack of memory, or a module that fails while `create` loads it can do. Closing its coroutine changes nothing, as in Lute. "Ends" is when the other VM has nothing left
//! to do, or a panic or a limit of its host ends it.
//!
//! | The call is | and belongs to | If the caller stops | If the other VM ends |
//! |---|---|---|---|
//! | being copied | the caller | the copy ends | the copy ends too, and the caller gets an error |
//! | in the [`Queue`], however busy the other VM is | the queue | the queue is closed, and drops it | the queue drops it, and so the caller gets an error |
//! | starting: taken, and its function starts in the next turn of `child.luau` | an [`AcceptedCall`] | the copy ends, and the function does not run. The last check in [`run_call`] is where it starts to run | [`Parent`] drops the answer until [`run_call`] has it, and Luau after that, and so the caller gets an error |
//! | running | an [`AcceptedCall`] | it goes on as in Lute, but no result is copied | [`let_go`] drops its answer as soon as its coroutine is closed, and Luau drops all of it with a coroutine that nothing refers to, when it collects that or the VM closes. So the caller gets an error |
//! | answered | the caller | dropped | nothing changes |
//!
//! And a VM through these:
//!
//! | The VM is | and belongs to | If the script that created it ends | If it panics |
//! |---|---|---|---|
//! | starting, and `create` waits | its thread and [`Children`] | it cannot, because `create` holds it up | nobody can report any more, which ends the wait |
//! | running | also the functions that call it | [released](Child::release) | as if it had ended |
//! | released, because nothing can call it or its module was refused | only [`Children`] | it takes no calls any more, and ends once nothing is left to do, as any script. Its creator waits for that as [`EndingVms`], after letting go of everything: it can be reading from a pipe that its creator writes to | as if it had ended |
//! | gone, with its thread locals | [`Children`], until all that it has created are gone too and the next is created | those that it has created are waited for | |
//!
//! As in Lute, nothing but the end of the process stops a VM that goes on for ever.

mod queue;

use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_int, c_void},
    future::poll_fn,
    io,
    mem::MaybeUninit,
    ptr,
    rc::Rc,
    sync::{Arc, mpsc},
    task::Poll,
    thread::{self, JoinHandle},
};

use luau_sys::*;
use tokio::sync::oneshot;

use self::queue::Queue;
use crate::{
    loaded,
    schedule::Finish,
    state::{
        NO_MEMORY, NativeFunction, abort_on_panic, bytes_at, push_text, raise, raise_text,
        set_function, text_of_error, try_copy,
    },
    tags::userdata::CALL,
    tasks::{drop_turns, spawn, wait_for_call, with_tasks},
    values::{CannotCopy, Values},
    vm::{Error, Offer, Vm},
};

/// The script of each such VM.
pub(crate) const SOURCE: &[u8] = include_bytes!("child.luau");

pub(crate) type NewVm = Arc<dyn Fn() -> Result<Vm, Error> + Send + Sync>;

/// The function of Lute's `vm`, for a [`Module`](crate::Module) of a VM with [`Vm::add_child_vms`].
///
/// `create(path)` loads the module at `path`, as `require` would, but in a new VM on a new thread. The script waits for that, with all its tasks. It gets a
/// table with a function for each one that the module returns under a text. A call of it runs that function in the other VM, and waits for its results while
/// other tasks go on. It is an error if that function fails. Arguments and results are copied: `nil`, booleans, numbers, vectors,
/// texts, buffers, and tables of these.
///
/// Once nothing in this one can call it any more, the other VM ends as a script does: when nothing that it has started is left to do. That is once Luau has collected
/// those functions, or the run of the script that created it ends. This VM waits for its thread when it is dropped, after it is closed: see [`Vm::close`].
pub fn vm_functions() -> Vec<Offer> {
    // SAFETY: any script may call it.
    vec![unsafe { Offer::without_integers(c"create", CREATE) }]
}

/// Also what native modules get as `create_vm`. Any script may call it.
pub(crate) const CREATE: NativeFunction = NativeFunction {
    call: create,
    resume: None,
};

/// What a script gets instead of values. It can have bytes that are no text for Rust.
type Failure = Vec<u8>;

type Answer = Result<Values, Failure>;

/// A call on its way to the other VM.
struct Request {
    /// Which of the functions that `child.luau` has found.
    function: usize,
    arguments: Values,
    answer: oneshot::Sender<Answer>,
}

/// The other VM, for the functions that call it. They all have this as their first upvalue, which [`wait_for_call`] keeps until a call is answered, also if its coroutine is closed. So nothing
/// releases this before.
#[derive(Default)]
struct Child(RefCell<Option<Running>>);

/// While it runs.
struct Running {
    requests: Arc<Queue<Request>>,
    thread: JoinHandle<()>,
}

impl Child {
    /// It ends once nothing is left to do. Does not wait for that.
    fn release(&self) {
        if let Some(running) = &*self.0.borrow() {
            running.requests.close();
        }
    }

    fn has_ended(&self) -> bool {
        let running = self.0.borrow();
        running
            .as_ref()
            .is_none_or(|running| running.thread.is_finished())
    }
}

/// Those that a script has created. Luau only [releases](Child::release) one that nothing can call any more: it can be waiting for something that another has, such as
/// the other end of a pipe, and Luau may let go of that one next.
#[derive(Default)]
pub(crate) struct Children {
    created: Vec<Rc<Child>>,
}

impl Children {
    fn add(&mut self, child: Rc<Child>) {
        let ended = self.created.extract_if(.., |other| other.has_ended());
        for running in ended.filter_map(|other| other.0.take()) {
            // Does not wait, because this thread has finished.
            join(running.thread);
        }
        self.created.push(child);
    }

    /// Does not wait for them.
    pub fn release(&self) {
        self.created.iter().for_each(|child| child.release());
    }

    pub fn into_ending(self) -> EndingVms {
        self.release();
        let running = self.created.iter().filter_map(|child| child.0.take());
        EndingVms {
            threads: running.map(|running| running.thread).collect(),
        }
    }
}

/// The VMs that the scripts of a closed VM have created. Nothing calls them any more, and dropping this waits until they have done all that they had
/// started, and their threads are gone.
///
/// See [`Vm::close`].
#[derive(Default)]
#[must_use = "dropping it waits"]
pub struct EndingVms {
    threads: Vec<JoinHandle<()>>,
}

impl Drop for EndingVms {
    fn drop(&mut self) {
        self.threads.drain(..).for_each(join);
    }
}

fn join<T>(thread: JoinHandle<T>) {
    // Rust has shown the panic, if there was one.
    drop(thread.join());
}

/// The other side of [`Child`], in its VM.
pub(crate) struct Parent {
    requests: Arc<Queue<Request>>,
    /// Gets the names of the functions, in a table, or why there are none. Nothing once it was told.
    ready: Cell<Option<mpsc::Sender<Result<Values, Failure>>>>,
    /// The call that `next_call` has returned, until [`run_call`] has it. So `refuse_calls` can answer it if there is no memory for its coroutine: Luau could take long to collect it.
    not_started: Cell<Option<Rc<AcceptedCall>>>,
}

impl Parent {
    /// For when the script has ended or given up: nothing takes them any more, and the VM can take a while to close. All callers whose function has not started get an error.
    pub fn refuse_calls(&self) {
        self.requests.close();
        if let Some(call) = self.not_started.take() {
            drop(call.answer.take());
        }
    }
}

impl Drop for Parent {
    fn drop(&mut self) {
        self.refuse_calls();
    }
}

/// The upvalues of the functions that [`create`] makes.
const CHILD: c_int = FIRST_UPVALUE;
const PLACE: c_int = FIRST_UPVALUE - 1;

unsafe extern "C-unwind" fn create(l: *mut lua_State) -> c_int {
    /// The places on the stack.
    const FUNCTIONS: c_int = 1;
    const HANDLE: c_int = 2;
    const NAMES: c_int = 3;

    unsafe extern "C-unwind" fn release_child(_: *mut lua_State, child: *mut c_void) {
        // SAFETY: Luau calls this once, for what is written below.
        abort_on_panic(|| unsafe { child.cast::<Rc<Child>>().read().release() });
    }

    // SAFETY: called by Luau, which gives each call room for a few values. Each index is of something pushed here.
    abort_on_panic(|| unsafe {
        luaL_checklstring(l, 1, &mut 0);
        let (new_vm, has_limits) = with_tasks(l, |tasks| {
            (tasks.new_child.clone(), tasks.limiter.has_limits())
        });
        if has_limits {
            raise(l, "a script with limits cannot create a VM");
        }
        let Some(new_vm) = new_vm else {
            raise(l, "this program has no VMs to create")
        };
        let path = bytes_at(l, 1).to_vec();
        let script = script_of_caller(l);
        // The other VM gets the name, but does not know what was loaded in this one.
        let is_maybe_loaded = loaded::is_maybe_at(l, 1);
        lua_settop(l, 0);
        lua_createtable(l, 0, 0);
        // Before the VM is there, so that Luau releases it whatever happens.
        const { assert!(align_of::<Rc<Child>>() <= 8, "Luau aligns to 8 bytes") };
        let handle = lua_newuserdatadtor(l, size_of::<Rc<Child>>(), Some(release_child));
        let child = Rc::new(Child::default());
        handle.cast::<Rc<Child>>().write(child.clone());
        let script_arguments = with_tasks(l, |tasks| {
            tasks.children.add(child.clone());
            tasks.script_arguments
        });

        // The run that they are for is not over, because this is a call of it.
        let started = start(
            new_vm,
            script,
            is_maybe_loaded,
            path,
            &*script_arguments,
            &child,
        );
        match started {
            Ok(names) => push(l, &names),
            Err(failure) => {
                // Now, and not when Luau collects it.
                child.release();
                // The line is that of the script.
                luaL_where(l, 1);
                push_text(l, &failure);
                lua_concat(l, 2);
                lua_error(l)
            }
        };
        add_functions(l, FUNCTIONS, HANDLE, NAMES);
        lua_settop(l, FUNCTIONS);
        1
    })
}

/// Sets a function under each name.
///
/// # Safety
/// `l` must be running a call, with room for a few values. At these places on its stack there must be a table for the functions, a userdata with the [`Child`] and the
/// table of the names.
unsafe fn add_functions(l: *mut lua_State, functions: c_int, child: c_int, names: c_int) {
    // SAFETY: as above. `call` gets the upvalues that it needs.
    unsafe {
        for place in 1..=lua_objlen(l, names) {
            lua_rawgeti(l, names, place);
            lua_pushvalue(l, child);
            lua_pushnumber(l, place.into());
            let name = lua_tolstring(l, -3, ptr::null_mut());
            lua_pushcclosurek(l, Some(call), name, 2, Some(all_values));
            lua_rawset(l, functions);
        }
    }
}

/// The name of the script or module that made the running call, from which `require` finds files.
///
/// # Safety
/// `l` must be running a call.
unsafe fn script_of_caller(l: *mut lua_State) -> CString {
    let mut info = MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. Luau fills in `source`, which ends with a zero.
    unsafe {
        if lua_getinfo(l, 1, c"s".as_ptr(), info.as_mut_ptr()) == 0 {
            // As if a C function had called it: a coroutine that has only this call. `require` does not work for either.
            return c"=[C]".to_owned();
        }
        CStr::from_ptr((*info.as_ptr()).source).to_owned()
    }
}

/// Returns the names of the module's functions once it is loaded. Whenever there is a thread then, `child` has it.
/// `is_maybe_loaded` says whether a script can have chosen the name `script`, for source that it has loaded.
fn start(
    new_vm: NewVm,
    script: CString,
    is_maybe_loaded: bool,
    path: Vec<u8>,
    script_arguments: &[&[u8]],
    child: &Child,
) -> Result<Values, Failure> {
    // The other VM can go on after the script that has them.
    let script_arguments = try_copy_all(script_arguments).ok_or(NO_MEMORY)?;
    let requests = Arc::new(Queue::new());
    let requests_of_thread = requests.clone();
    let (ready, names) = mpsc::channel();
    // Both senders move to the new threads, so that `recv` below ends if the VM ends without a word.
    let ready_of_vm = ready.clone();
    let run_vm = move || {
        let ready = ready_of_vm;
        let parent = Parent {
            requests: requests_of_thread,
            ready: Cell::new(Some(ready.clone())),
            not_started: Cell::new(None),
        };
        // After `create` nobody hears it, but then it was reported.
        let refuse = |error: Error| drop(ready.send(Err(error.into())));
        match new_vm() {
            Ok(mut vm) => {
                let script_arguments: Vec<_> = script_arguments.iter().map(Vec::as_slice).collect();
                vm.run_as_child(&script, is_maybe_loaded, &path, &script_arguments, parent)
                    .unwrap_or_else(refuse);
                vm.close()
            }
            Err(error) => {
                refuse(error);
                EndingVms::default()
            }
        }
    };
    let on_failure = move |error| drop(ready.send(Err(cannot_start(&error))));
    let thread = spawn_until_gone(run_vm, on_failure).map_err(|error| cannot_start(&error))?;
    child.0.replace(Some(Running { requests, thread }));
    let names = names.recv();
    names.unwrap_or_else(|_| Err("the other VM has ended".into()))
}

/// Nothing if there is no memory for it.
fn try_copy_all(texts: &[&[u8]]) -> Option<Vec<Vec<u8>>> {
    let mut copies = Vec::new();
    copies.try_reserve_exact(texts.len()).ok()?;
    for text in texts {
        copies.push(try_copy(text)?);
    }
    Some(copies)
}

/// Runs this on a thread with the stack that a VM needs. The result is the handle of another thread, which joins that one.
///
/// Rust says that a thread is finished before it has dropped its thread locals, and those could be waiting for another VM. The other thread has none, and is only
/// finished when all of the first is gone. It also waits for the VMs that `run_vm` returns, and only then, because one of them can be waiting for something that
/// the first still has. `on_failure` runs on it if the first cannot start.
fn spawn_until_gone(
    run_vm: impl FnOnce() -> EndingVms + Send + 'static,
    on_failure: impl FnOnce(io::Error) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    /// Enough to start a thread and wait for it.
    const SMALL_STACK: usize = 128 << 10;

    let see_to_the_end = move || {
        let vm = thread::Builder::new().stack_size(Vm::STACK_SIZE);
        match vm.spawn(run_vm) {
            Ok(thread) => {
                // The caller of `create` waits until nobody can report anything any more.
                drop(on_failure);
                // Dropping the VMs that it returns waits for them.
                join(thread);
            }
            Err(error) => on_failure(error),
        }
    };
    let small = thread::Builder::new().stack_size(SMALL_STACK);
    small.spawn(see_to_the_end)
}

fn cannot_start(error: &io::Error) -> Failure {
    format!("cannot start a thread: {error}").into()
}

/// Runs a function in the other VM.
unsafe extern "C-unwind" fn call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, and `create` made the upvalues. The upvalue keeps the `Rc<Child>` as long as the function is there, but the VM can have ended before.
    abort_on_panic(|| unsafe {
        let child = &*lua_touserdata(l, CHILD).cast::<Rc<Child>>();
        let (answer, answered) = oneshot::channel();
        let requests = child
            .0
            .borrow()
            .as_ref()
            .map(|running| running.requests.clone());
        // If the VM has ended, this drops `answer`, and there is no need to copy anything.
        let requests = requests.filter(|requests| !requests.is_closed());
        if let Some(requests) = requests {
            let arguments = match Values::read(l, 1, &|| !requests.is_closed()) {
                Ok(arguments) => Some(arguments),
                Err(_) if requests.is_closed() => None,
                Err(_) => {
                    make_room_to_raise(l);
                    raise(l, CannotCopy::TEXT)
                }
            };
            if let Some(arguments) = arguments {
                let added = requests.add(Request {
                    function: luaL_checknumber(l, PLACE) as usize,
                    arguments,
                    answer,
                });
                if added.is_err() {
                    make_room_to_raise(l);
                    raise(l, NO_MEMORY);
                }
            }
        }
        wait_for_call(
            l,
            Box::pin(async move {
                let result = answered.await.unwrap_or_else(|_| {
                    // It has ended, or the coroutine that had this call was closed or collected.
                    Err("nothing in the other VM goes on with this call".into())
                });
                let finish: Finish = Box::new(move |state| {
                    state.return_pushed(|l| match result {
                        Ok(results) => push(l, &results),
                        Err(failure) => raise_text(l, &failure),
                    })
                });
                finish
            }),
        )
    })
}

/// Goes on after a [`call`]. As in Lute, it returns all that has come onto its stack since, also from turns that others gave to the coroutine meanwhile.
unsafe extern "C-unwind" fn all_values(l: *mut lua_State, _: c_int) -> c_int {
    // SAFETY: called by Luau. `wait_for_call` has left nothing there.
    unsafe { lua_gettop(l) }
}

/// Makes the VM of the main state ready for [`set_globals`].
///
/// # Safety
/// `l` must be running a protected call in a VM where no script has run.
pub(crate) unsafe fn prepare(l: *mut lua_State) {
    unsafe extern "C-unwind" fn drop_call(_: *mut lua_State, call: *mut c_void) {
        // SAFETY: Luau calls this once, for what `next_call` has written.
        abort_on_panic(|| unsafe { call.cast::<Rc<AcceptedCall>>().drop_in_place() });
    }
    // SAFETY: as above. Nothing has this tag yet.
    unsafe { lua_setuserdatadtor(l, CALL, Some(drop_call)) };
}

/// What `child.luau` finds in its globals. Each is sound to call from any script all the same.
///
/// # Safety
/// `l` must be the state of that script, running a protected call. Its VM must have a [`Parent`].
pub(crate) unsafe fn set_globals(l: *mut lua_State, path: &[u8]) {
    let function = |call| NativeFunction { call, resume: None };
    let run_call = NativeFunction {
        call: run_call,
        resume: Some(answer_when_done),
    };
    // SAFETY: as above, and there is room for a few values.
    unsafe {
        push_text(l, path);
        lua_setfield(l, LUA_GLOBALSINDEX, c"path".as_ptr());
        for (name, function) in [
            (c"ready", function(ready)),
            (c"refuse", function(refuse)),
            (c"give_up", function(give_up)),
            (c"next_call", function(next_call)),
            (c"copy_arguments", function(copy_arguments)),
            (c"answer_call", function(answer_call)),
            (c"run_call", run_call),
            (c"let_go", function(let_go)),
            (c"text_of", function(text_of)),
            (c"spawn", function(spawn)),
        ] {
            set_function(l, LUA_GLOBALSINDEX, name, function);
        }
    }
}

/// # Safety
/// `l` must be running a call in a VM with a [`Parent`].
unsafe fn parent_of(l: *mut lua_State) -> Rc<Parent> {
    // SAFETY: as above.
    unsafe { with_tasks(l, |tasks| tasks.parent.clone()) }
        .expect("only such a VM has these functions")
}

/// `ready(names)`
unsafe extern "C-unwind" fn ready(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        if lua_type(l, 1) != LUA_TTABLE {
            raise(l, "the names must be in a table");
        }
        let names = Values::read(l, 1, &|| true).map_err(|_| CannotCopy::TEXT.into());
        tell_creator(l, names);
        0
    })
}

/// `refuse(problem)`
unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let problem = text_of_error(l, 1).unwrap_or_default();
        tell_creator(l, Err(problem));
        0
    })
}

/// `give_up(problem)` raises this error of `child.luau` itself, such as for lack of memory. Nothing takes calls any more then, so nobody may wait for that while what the module has started goes on.
unsafe extern "C-unwind" fn give_up(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        lua_settop(l, 1);
        tell_creator(l, Err(text_of_error(l, 1).unwrap_or_default()));
        parent_of(l).refuse_calls();
        lua_error(l)
    })
}

/// Tells `create` the names of the functions, or why there are none, unless it knows already. If the module could not be loaded, what it has started does not go on, as in Lute.
///
/// # Safety
/// `l` must be running a call in a VM with a [`Parent`].
unsafe fn tell_creator(l: *mut lua_State, names: Result<Values, Failure>) {
    // SAFETY: as above.
    unsafe {
        if let Some(ready) = parent_of(l).ready.take() {
            if names.is_err() {
                drop_turns(l);
            }
            // It waits for this.
            let _ = ready.send(names);
        }
    }
}

/// A call, in a userdata that only `child.luau` and the stack of [`run_call`] have. [`Parent`] has the call too until its function starts. After that, Luau drops it if nothing goes on with the coroutine that runs it, and
/// then the caller gets an error. It is in an `Rc` because [`answer_when_done`] still uses it when its place on the stack is gone.
struct AcceptedCall {
    arguments: Cell<Option<Values>>,
    /// Whether its function has raised an error.
    has_failed: Cell<bool>,
    answer: Cell<Option<oneshot::Sender<Answer>>>,
}

impl AcceptedCall {
    /// Whether the caller still waits. If not, there is no need to copy anything for it.
    fn is_wanted(&self) -> bool {
        let answer = self.answer.take();
        let is_wanted = answer.as_ref().is_some_and(|answer| !answer.is_closed());
        self.answer.set(answer);
        is_wanted
    }

    fn answer(&self, answer: Answer) {
        if let Some(caller) = self.answer.take() {
            // The caller can have stopped waiting.
            let _ = caller.send(answer);
        }
    }
}

/// `next_call()` waits until there is a call, and returns the first one for [`run_call`], and the place of its function. Returns nothing if none can come any more.
unsafe extern "C-unwind" fn next_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let parent = parent_of(l);
        wait_for_call(
            l,
            Box::pin(async move {
                poll_fn(|context| {
                    if parent.requests.poll_waiting(context) {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                })
                .await;
                let finish: Finish = Box::new(move |state| {
                    // Only now, so that until then the queue has every call that has not started.
                    let request = parent.requests.take();
                    state.return_pushed(|l| match request {
                        Some(request) => push_request(l, request),
                        None => 0,
                    })
                });
                finish
            }),
        )
    })
}

/// Pushes what `next_call` returns.
///
/// # Safety
/// `l` must be running a call in a VM that is [prepared](prepare).
unsafe fn push_request(l: *mut lua_State, request: Request) -> c_int {
    const {
        assert!(
            align_of::<Rc<AcceptedCall>>() <= 8,
            "Luau aligns to 8 bytes"
        )
    };
    // SAFETY: as above, with room for a few values. Nothing of Luau comes between getting the memory and writing it.
    unsafe {
        let memory = lua_newuserdatatagged(l, size_of::<Rc<AcceptedCall>>(), CALL);
        let call = Rc::new(AcceptedCall {
            arguments: Cell::new(Some(request.arguments)),
            has_failed: Cell::new(false),
            answer: Cell::new(Some(request.answer)),
        });
        memory.cast::<Rc<AcceptedCall>>().write(call.clone());
        parent_of(l).not_started.set(Some(call));
        lua_pushnumber(l, request.function as f64);
    }
    2
}

/// The places on the stack of [`run_call`], which are its arguments. The order lets it call the functions among them without making anything, because an error of `run_call` itself would leave the
/// caller without an answer.
const ANSWER_CALL: c_int = 1;
const ACCEPTED: c_int = 2;
const FUNCTION: c_int = 3;
const COPY_ARGUMENTS: c_int = 4;
const CALL_TO_COPY: c_int = 5;

/// `run_call(answer_call, call, called, copy_arguments, call)` runs the function with the arguments of the call, and answers it. This is in Rust, and catches errors as Luau's `pcall` does, so that
/// the function finds nothing of `child.luau` below it: neither `debug.traceback` nor a line in an error shows more than in Lute.
///
/// The function does not run if the caller has stopped waiting. The called function can get `run_call` with `debug.info`, but never a call, without which `run_call` only raises an error.
unsafe extern "C-unwind" fn run_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau. What it calls is there, and an error of that is the only value that it leaves.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l, ACCEPTED);
        parent_of(l).not_started.take();
        lua_settop(l, CALL_TO_COPY);
        let status = lua_pcall(l, CALL_TO_COPY - COPY_ARGUMENTS, LUA_MULTRET, 0);
        // It can have stopped during the last value.
        if !call.is_wanted() {
            return 0;
        }
        if status != LUA_OK {
            return answer_when_done(l, status);
        }
        // Luau always goes on in `answer_when_done`, also if the function does not wait.
        lua_pcallyieldable(l, lua_gettop(l) - FUNCTION, LUA_MULTRET, 0)
    })
}

/// `copy_arguments(call)` returns the arguments of the call.
unsafe extern "C-unwind" fn copy_arguments(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l, 1);
        lua_settop(l, 1);
        let arguments = call.arguments.take();
        let count = arguments.map(|arguments| arguments.push(l, &|| call.is_wanted()));
        count.map_or(0, |count| count.unwrap_or_else(|_| raise_cannot_copy(l)))
    })
}

/// Goes on once the function has ended, and answers the call.
unsafe extern "C-unwind" fn answer_when_done(l: *mut lua_State, status: c_int) -> c_int {
    // SAFETY: called by Luau, for `run_call`. The results are in the place of the function. An error is the last value, and others can be below it.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l, ACCEPTED);
        call.has_failed.set(status != LUA_OK);
        // What failed can have left so much below its error that there is no room for more.
        if status != LUA_OK && lua_gettop(l) > FUNCTION {
            lua_replace(l, FUNCTION);
            lua_settop(l, FUNCTION);
        }
        // Where the error is, if there is one. If it is a text, no memory of Luau is needed to read it, and so this needs neither `lua_pcall` nor
        // `answer_call`, which a stopped VM does not start: one that is out of memory says so this way.
        let error = lua_gettop(l);
        if status != LUA_OK && lua_type(l, error) == LUA_TSTRING {
            call.answer(Err(text_of_error(l, error).unwrap_or_default()));
        // With all that is behind `answer_call`.
        } else if lua_pcall(l, error - ANSWER_CALL, 0, 0) != LUA_OK {
            // What `answer_call` has raised is the only value from there on. To make a text of anything else could fail too.
            let why =
                (lua_type(l, ANSWER_CALL) == LUA_TSTRING).then(|| text_of_error(l, ANSWER_CALL));
            // Lute's words.
            call.answer(Err(why
                .flatten()
                .unwrap_or_else(|| "cross-VM call failed".into())));
        }
        0
    })
}

/// `answer_call(call, ...)` answers with the results, or with an error that is the only one of these. If this raises an error, there is no answer yet.
unsafe extern "C-unwind" fn answer_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l, 1);
        if !call.is_wanted() {
            return 0;
        }
        call.answer(if call.has_failed.get() {
            // Lute's words.
            Err(text_of_error(l, 2).unwrap_or_else(|| "cross-VM call failed".into()))
        } else {
            let results = Values::read(l, 2, &|| call.is_wanted());
            results.map_err(|_| CannotCopy::TEXT.into())
        });
        0
    })
}

/// `let_go(call)` is for when the coroutine of a call has ended or was closed. If there is no answer yet, the caller gets an error.
unsafe extern "C-unwind" fn let_go(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        drop(accepted_call(l, 1).answer.take());
        0
    })
}

/// # Safety
/// `l` must be running a call.
unsafe fn accepted_call(l: *mut lua_State, place: c_int) -> Rc<AcceptedCall> {
    // SAFETY: as above. Only `push_request` makes a userdata with this tag.
    unsafe {
        let call = lua_touserdatatagged(l, place, CALL).cast::<Rc<AcceptedCall>>();
        let call = call.as_ref();
        call.unwrap_or_else(|| raise(l, "a call expected")).clone()
    }
}

/// `text_of(problem)` returns [`text_of_error`], or `nil`.
unsafe extern "C-unwind" fn text_of(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values.
    abort_on_panic(|| unsafe {
        match text_of_error(l, 1) {
            Some(text) => push_text(l, &text),
            None => lua_pushnil(l),
        }
        1
    })
}

/// # Safety
/// `l` must be running a call.
unsafe fn push(l: *mut lua_State, values: &Values) -> c_int {
    // SAFETY: as above.
    unsafe {
        let count = values.push(l, &|| true);
        count.unwrap_or_else(|_| raise_cannot_copy(l))
    }
}

/// Without a line, because the call of these results was made long ago.
///
/// # Safety
/// `l` must be running a call.
unsafe fn raise_cannot_copy(l: *mut lua_State) -> ! {
    // SAFETY: as above.
    unsafe {
        make_room_to_raise(l);
        raise_text(l, CannotCopy::TEXT.as_bytes())
    }
}

/// The stack can be full of what was to be copied.
///
/// # Safety
/// `l` must be running a call, which uses nothing of its stack any more.
unsafe fn make_room_to_raise(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe { lua_settop(l, 0) };
}

#[cfg(test)]
mod tests;
