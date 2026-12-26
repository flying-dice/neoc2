//! Lute's `vm.create`: a script calls the functions of a module that runs in a VM of its own, on a thread of its own.
//!
//! The two VMs share no memory of Luau. A [`Request`] goes one way and its answer the other, with copies of the values. The other VM runs a script
//! too, `child.luau`, which waits for requests as any script waits for something.
//!
//! A call goes through these states. "Stops" is when the coroutine of the caller is closed, or its script or VM ends. "Ends" is when the other VM has nothing left
//! to do, or a panic or a limit of its host ends it.
//!
//! | The call is | and belongs to | If the caller stops | If the other VM ends |
//! |---|---|---|---|
//! | being copied | the caller | the copy ends | the copy ends too, and the caller gets an error |
//! | in the [`Queue`], however busy the other VM is | the queue, and the caller has a [`Withdrawal`] | it is taken out | the queue drops it, and so the caller gets an error |
//! | starting: taken in the same turn in which its function starts | an [`AcceptedCall`] | the copy ends, and the function does not run. The last check in [`run_call`] is where it starts to run | dropped with it, and so an error |
//! | running | an [`AcceptedCall`] | it goes on as in Lute, but no result is copied | as above, also if only its coroutine is collected |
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

use self::queue::{Queue, Withdrawal};
use crate::{
    schedule::Finish,
    state::{
        NativeFunction, abort_on_panic, bytes_at, push_text, raise, raise_text, set_function,
        text_of_coded_error,
    },
    tags::userdata::CALL,
    tasks::{check_can_wait, drop_turns, finish_wait_for_call, spawn, wait_for_call, with_tasks},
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
    let create = NativeFunction {
        call: create,
        resume: None,
    };
    // SAFETY: any script may call it.
    vec![unsafe { Offer::without_integers(c"create", create) }]
}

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

/// The other VM, for the functions that call it. They all have this as an upvalue, and while a call waits, its function is on the stack.
#[derive(Default)]
struct Child(RefCell<Option<Running>>);

/// While it runs.
struct Running {
    requests: Arc<Queue<Request>>,
    /// Tells whether something failed there.
    thread: JoinHandle<bool>,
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
    /// Whether something failed in one that is gone already.
    has_failed: bool,
}

impl Children {
    fn add(&mut self, child: Rc<Child>) {
        let ended = self.created.extract_if(.., |other| other.has_ended());
        for running in ended.filter_map(|other| other.0.take()) {
            // Does not wait, because this thread has finished.
            self.has_failed |= has_failed(running.thread);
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
            has_failed: self.has_failed,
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
    threads: Vec<JoinHandle<bool>>,
    has_failed: bool,
}

impl EndingVms {
    /// Waits for them, and returns whether one had an error that nothing caught, at any time. It was [reported](Vm::report_failed_tasks) there.
    pub fn have_failed(mut self) -> bool {
        self.join();
        self.has_failed
    }

    fn join(&mut self) {
        for thread in self.threads.drain(..) {
            self.has_failed |= has_failed(thread);
        }
    }
}

impl Drop for EndingVms {
    fn drop(&mut self) {
        self.join();
    }
}

/// Waits for the thread of another VM.
fn has_failed(thread: JoinHandle<bool>) -> bool {
    // Rust has shown the panic, if there was one.
    thread.join().unwrap_or(true)
}

/// The other side of [`Child`], in its VM.
pub(crate) struct Parent {
    requests: Arc<Queue<Request>>,
    /// Gets the names of the functions, in a table, or why there are none.
    ready: mpsc::Sender<Result<Values, Failure>>,
}

impl Parent {
    /// For when the script has ended: nothing takes them any more, and the VM can take a while to close.
    pub fn refuse_calls(&self) {
        self.requests.close();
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
        lua_settop(l, 0);
        lua_createtable(l, 0, 0);
        // Before the VM is there, so that Luau releases it whatever happens.
        const { assert!(align_of::<Rc<Child>>() <= 8, "Luau aligns to 8 bytes") };
        let handle = lua_newuserdatadtor(l, size_of::<Rc<Child>>(), Some(release_child));
        let child = Rc::new(Child::default());
        handle.cast::<Rc<Child>>().write(child.clone());
        with_tasks(l, |tasks| tasks.children.add(child.clone()));

        match start(new_vm, script, path, &child) {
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
            // As an upvalue too, because Luau only keeps the address of the name.
            lua_pushvalue(l, -3);
            let name = lua_tolstring(l, -1, ptr::null_mut());
            lua_pushcclosurek(l, Some(call), name, 3, Some(finish_wait_for_call));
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
fn start(new_vm: NewVm, script: CString, path: Vec<u8>, child: &Child) -> Result<Values, Failure> {
    let requests = Arc::new(Queue::new());
    let requests_of_thread = requests.clone();
    let (ready, names) = mpsc::channel();
    // Only the thread keeps this, so that there is an end to wait for if it ends without a word.
    let ready_of_vm = ready.clone();
    let run_vm = move || {
        let ready = ready_of_vm;
        let parent = Parent {
            requests: requests_of_thread,
            ready: ready.clone(),
        };
        // After `create` nobody hears it, but then it was reported.
        let refuse = |error: Error| drop(ready.send(Err(error.into())));
        match new_vm() {
            Ok(mut vm) => {
                let result = vm.run_as_child(&script, &path, parent);
                let has_failed = result.is_err();
                result.unwrap_or_else(refuse);
                let mut ending = vm.close();
                ending.has_failed |= has_failed;
                ending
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

/// Runs this on a thread with the stack that a VM needs. The result is the handle of another thread, which joins that one.
///
/// Rust says that a thread is finished before it has dropped its thread locals, and those could be waiting for another VM. The other thread has none, and is only
/// finished when all of the first is gone. It also waits for the VMs that `run_vm` returns, and only then, because one of them can be waiting for something that
/// the first still has. It returns whether something failed in any of them. `on_failure` runs on it if the first cannot start.
fn spawn_until_gone(
    run_vm: impl FnOnce() -> EndingVms + Send + 'static,
    on_failure: impl FnOnce(io::Error) + Send + 'static,
) -> io::Result<JoinHandle<bool>> {
    /// Enough to start a thread and wait for it.
    const SMALL_STACK: usize = 128 << 10;

    let see_to_the_end = move || {
        let vm = thread::Builder::new().stack_size(Vm::STACK_SIZE);
        match vm.spawn(run_vm) {
            Ok(thread) => {
                // The caller of `create` waits until nobody can report anything any more.
                drop(on_failure);
                // Rust has shown the panic, if there was one.
                thread.join().map_or(true, EndingVms::have_failed)
            }
            Err(error) => {
                on_failure(error);
                // The script that wanted to create it hears of that.
                false
            }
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
        // Before the other VM gets something to do.
        check_can_wait(l);
        let child = &*lua_touserdata(l, CHILD).cast::<Rc<Child>>();
        let (answer, answered) = oneshot::channel();
        let requests = child
            .0
            .borrow()
            .as_ref()
            .map(|running| running.requests.clone());
        // If the VM has ended, this drops `answer`, and there is no need to copy anything.
        let requests = requests.filter(|requests| !requests.is_closed());
        let withdrawal: Option<Withdrawal<_>> = requests.and_then(|requests| {
            let arguments = match Values::read(l, 1, &|| !requests.is_closed()) {
                Ok(arguments) => arguments,
                Err(_) if requests.is_closed() => return None,
                Err(_) => {
                    make_room_to_raise(l);
                    raise(l, CannotCopy::TEXT)
                }
            };
            requests.add(Request {
                function: luaL_checknumber(l, PLACE) as usize,
                arguments,
                answer,
            })
        });
        wait_for_call(
            l,
            Box::pin(async move {
                // Takes the request back if this is dropped, so that none pile up while the other VM is busy.
                let _withdrawal = withdrawal;
                let result = answered.await.unwrap_or_else(|_| {
                    // It has ended, or Luau has collected the coroutine that had it.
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

/// Makes the VM of the main state ready for [`set_globals`].
///
/// # Safety
/// `l` must be running a protected call in a VM where no script has run.
pub(crate) unsafe fn prepare(l: *mut lua_State) {
    unsafe extern "C-unwind" fn drop_call(_: *mut lua_State, call: *mut c_void) {
        // SAFETY: Luau calls this once, for what `next_call` has written.
        abort_on_panic(|| unsafe { call.cast::<AcceptedCall>().drop_in_place() });
    }
    // SAFETY: as above. Nothing has this tag yet.
    unsafe { lua_setuserdatadtor(l, CALL, Some(drop_call)) };
}

/// What `child.luau` finds in its globals, and takes away from there before it loads the module. Each is sound to call from any script all the same.
///
/// # Safety
/// `l` must be the state of that script, running a protected call. Its VM must have a [`Parent`].
pub(crate) unsafe fn set_globals(l: *mut lua_State, path: &[u8]) {
    let function = |call| NativeFunction { call, resume: None };
    let next_call = NativeFunction {
        call: next_call,
        resume: Some(finish_wait_for_call),
    };
    let run_call = NativeFunction {
        call: run_call,
        resume: Some(finish_call),
    };
    // SAFETY: as above, and there is room for a few values.
    unsafe {
        push_text(l, path);
        lua_setfield(l, LUA_GLOBALSINDEX, c"path".as_ptr());
        lua_pushvalue(l, LUA_GLOBALSINDEX);
        lua_setfield(l, LUA_GLOBALSINDEX, c"globals".as_ptr());
        for (name, function) in [
            (c"ready", function(ready)),
            (c"refuse", function(refuse)),
            (c"next_call", next_call),
            (c"run_call", run_call),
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
        let parent = parent_of(l);
        let names = Values::read(l, 1, &|| true).map_err(|_| CannotCopy::TEXT.into());
        // `create` hears only the first one.
        let _ = parent.ready.send(names);
        0
    })
}

/// `refuse(problem)`. As in Lute, what the module has started does not go on then.
unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let problem = text_argument(l, 1);
        drop_turns(l);
        let _ = parent_of(l).ready.send(Err(problem));
        0
    })
}

/// A call, as a userdata that only `child.luau` and the stack of [`run_call`] have. So Luau drops it if nothing goes on with the coroutine that runs it, and
/// then the caller gets an error.
struct AcceptedCall {
    arguments: Cell<Option<Values>>,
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

/// `next_call()` waits until there is a call, and returns the first one for [`run_call`], and the place of its function. Returns nothing if there is none any more
/// when it has its turn, and `false` if none can come any more.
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
                    // Only now, because other tasks can have their turn between the two. Until then the caller can take it back.
                    let request = parent.requests.take();
                    let is_over = request.is_none() && parent.requests.is_closed();
                    state.return_pushed(|l| match request {
                        Some(request) => push_request(l, request),
                        None if is_over => {
                            lua_pushboolean(l, 0);
                            1
                        }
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
    const { assert!(align_of::<AcceptedCall>() <= 8, "Luau aligns to 8 bytes") };
    // SAFETY: as above, with room for a few values. Nothing comes between getting the memory and writing it.
    unsafe {
        let memory = lua_newuserdatatagged(l, size_of::<AcceptedCall>(), CALL);
        memory.cast::<AcceptedCall>().write(AcceptedCall {
            arguments: Cell::new(Some(request.arguments)),
            answer: Cell::new(Some(request.answer)),
        });
        lua_pushnumber(l, request.function as f64);
    }
    2
}

/// The places on the stack of [`run_call`].
const ACCEPTED: c_int = 1;
const FUNCTION: c_int = 2;

/// `run_call(call, called)` runs the function with the arguments of the call, and answers it. This is in Rust, and catches errors as Luau's `pcall` does, so that
/// the function finds nothing of `child.luau` below it: neither `debug.traceback` nor a line in an error shows more than in Lute.
///
/// The function does not run if the caller has stopped waiting. It can find this one with `debug.info`, but not the call.
unsafe extern "C-unwind" fn run_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l);
        lua_settop(l, FUNCTION);
        let arguments = call.arguments.take();
        let is_copied =
            arguments.is_some_and(|arguments| arguments.push(l, &|| call.is_wanted()).is_ok());
        // It can have stopped during the last value.
        if !call.is_wanted() {
            return 0;
        }
        if !is_copied {
            call.answer(Err(CannotCopy::TEXT.into()));
            return 0;
        }
        // Luau always goes on in `finish_call`, also if the function does not wait.
        lua_pcallyieldable(l, lua_gettop(l) - FUNCTION, LUA_MULTRET, 0)
    })
}

/// Goes on once the function has ended, and answers the call.
unsafe extern "C-unwind" fn finish_call(l: *mut lua_State, status: c_int) -> c_int {
    // SAFETY: called by Luau, for `run_call`. The results are in the place of the function. An error is the last value, and others can be below it.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l);
        if !call.is_wanted() {
            return 0;
        }
        call.answer(if status == LUA_OK {
            let results = Values::read(l, FUNCTION, &|| call.is_wanted());
            results.map_err(|_| CannotCopy::TEXT.into())
        } else {
            // Lute's words.
            // What failed can have left so much below it that there is no room for its text.
            if lua_gettop(l) > FUNCTION {
                lua_replace(l, FUNCTION);
                lua_settop(l, FUNCTION);
            }
            let text = text_of_error(l, FUNCTION);
            Err(text.unwrap_or_else(|| "cross-VM call failed".into()))
        });
        0
    })
}

/// # Safety
/// `l` must be running [`run_call`], and the result must not be used after that.
unsafe fn accepted_call<'call>(l: *mut lua_State) -> &'call AcceptedCall {
    // SAFETY: as above. Only `push_request` makes a userdata with this tag.
    unsafe {
        let call = lua_touserdatatagged(l, ACCEPTED, CALL).cast::<AcceptedCall>();
        call.as_ref().unwrap_or_else(|| raise(l, "a call expected"))
    }
}

/// # Safety
/// `l` must be running a call.
unsafe fn text_argument(l: *mut lua_State, index: c_int) -> Failure {
    // SAFETY: as above.
    unsafe {
        luaL_checklstring(l, index, &mut 0);
        bytes_at(l, index).to_vec()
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

/// What a VM can tell another of an error, as in Lute: a text, also a number. Errors of Rust functions are texts in Lute. Here they are tables, of which this returns what they show.
///
/// # Safety
/// `l` must be running a call, with room for a few values. The index must be positive.
unsafe fn text_of_error(l: *mut lua_State, index: c_int) -> Option<Failure> {
    // SAFETY: as above.
    unsafe {
        match lua_type(l, index) {
            // Puts the text of a number in its place.
            LUA_TSTRING | LUA_TNUMBER => Some(text_argument(l, index)),
            LUA_TTABLE => text_of_coded_error(l, index),
            _ => None,
        }
    }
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

/// Without a line: `create` adds none for names that are too many, and the call of these results was made long ago.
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
