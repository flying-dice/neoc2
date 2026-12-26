//! Lute's `vm.create`: a script calls the functions of a module that runs in a VM of its own, on a thread of its own.
//!
//! The two VMs share no memory of Luau. A [`Request`] goes one way and its answer the other, with copies of the values. The other VM runs a script
//! too, `child.luau`, which waits for requests as any script waits for something.
//!
//! A call goes through these states. "Stops" is when the coroutine of the caller is closed, or its script or VM ends. "Dies" is when the other VM ends, for
//! any reason. The queue closes when its script ends, or after a panic when its [`Parent`] is dropped. Calls that are running get their error once Luau lets go of them, at the latest as the VM closes.
//!
//! | The call is | and belongs to | If the caller stops | If the other VM dies |
//! |---|---|---|---|
//! | being copied | the caller | the copy ends | the copy ends too, and the caller gets an error |
//! | in the [`Queue`], however busy the other VM is | the queue, and the caller has a [`Withdrawal`] | it is taken out | the queue drops it, and so the caller gets an error |
//! | starting: taken in the same turn in which its function starts | an [`AcceptedCall`] | the copy ends, and the function does not run. The last check in [`arguments_of`] is where it starts to run | dropped with it, and so an error |
//! | running | an [`AcceptedCall`] | it goes on as in Lute, but no result is copied | as above, also if only its coroutine is collected |
//! | answered | the caller | dropped | nothing changes |
//!
//! And a VM through these:
//!
//! | The VM is | and belongs to | If the script that created it ends or is stopped | If it panics |
//! |---|---|---|---|
//! | starting, and `create` waits | its thread and [`Children`] | [`StopSwitch::while_held_up`] ends the wait | nobody can report any more, which ends the wait |
//! | running | also the functions that call it | it is told to stop, with all that it has created. Its creator waits for it as [`EndingVms`], after letting go of everything: it can be reading from a pipe that its creator writes to | as if it had ended |
//! | stopping, because nothing can call it or it was refused | only [`Children`] | waited for | as if it had ended |
//! | gone, with its thread locals | [`Children`], until all that it has created are gone too and the next is created | those that it has created are waited for | |
//!
//! Only a function of Rust, or one of Luau's own that takes long, keeps a VM from stopping. Nothing waits for that but [`EndingVms`].

mod queue;

use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, CString, c_int, c_void},
    future::poll_fn,
    io,
    mem::MaybeUninit,
    rc::Rc,
    sync::{Arc, mpsc},
    task::Poll,
    thread::{self, JoinHandle},
};

use luau_sys::*;
use tokio::sync::oneshot;

use self::queue::{Queue, Withdrawal};
use crate::{
    limits::StopSwitch,
    schedule::Finish,
    state::{
        NativeFunction, abort_on_panic, bytes_at, push_text, raise, raise_text, set_function,
        text_of_coded_error,
    },
    tags::userdata::CALL,
    tasks::{check_can_wait, finish_wait_for_call, spawn, wait_for_call, with_tasks},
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
/// The other VM ends, with all that it still does, when nothing in this one can call it any more: once Luau has collected those
/// functions, or the run of the script that created it ends. This VM waits for its thread when it is dropped, after it is closed: see [`Vm::close`]. Only a Rust function, or one of Luau's own that takes long, can hold it up.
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
    stop: Arc<StopSwitch>,
    thread: JoinHandle<()>,
}

impl Child {
    /// Does not wait for it.
    fn stop(&self) {
        if let Some(running) = &*self.0.borrow() {
            running.stop.stop();
        }
    }

    fn has_ended(&self) -> bool {
        let running = self.0.borrow();
        running
            .as_ref()
            .is_none_or(|running| running.thread.is_finished())
    }
}

/// Those that a script has created. Luau only [stops](Child::stop) one that nothing can call any more: it can be waiting for something that another has, such as
/// the other end of a pipe, and Luau may let go of that one next.
#[derive(Default)]
pub(crate) struct Children(Vec<Rc<Child>>);

impl Children {
    fn add(&mut self, child: Rc<Child>) {
        self.0.retain(|other| !other.has_ended());
        self.0.push(child);
    }

    /// Does not wait for them.
    pub fn stop(&self) {
        self.0.iter().for_each(|child| child.stop());
    }

    pub fn into_ending(self) -> EndingVms {
        self.stop();
        let running = self.0.iter().filter_map(|child| child.0.take());
        EndingVms(running.map(|running| running.thread).collect())
    }
}

/// The VMs that the scripts of a closed VM have created. They were told to stop, and dropping this waits until their threads are gone.
///
/// See [`Vm::close`].
#[derive(Default)]
#[must_use = "dropping it waits"]
pub struct EndingVms(Vec<JoinHandle<()>>);

impl Drop for EndingVms {
    fn drop(&mut self) {
        for thread in self.0.drain(..) {
            // Rust has shown the panic, if there was one.
            let _ = thread.join();
        }
    }
}

/// The other side of [`Child`], in its VM.
pub(crate) struct Parent {
    requests: Arc<Queue<Request>>,
    /// Gets the names of the functions, in a table, or why there are none.
    ready: mpsc::Sender<Result<Values, Failure>>,
    /// Stops the scripts of this VM.
    stop: Arc<StopSwitch>,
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

    unsafe extern "C-unwind" fn stop_child(_: *mut lua_State, child: *mut c_void) {
        // SAFETY: Luau calls this once, for what is written below.
        abort_on_panic(|| unsafe { child.cast::<Rc<Child>>().read().stop() });
    }

    // SAFETY: called by Luau, which gives each call room for a few values. Each index is of something pushed here.
    abort_on_panic(|| unsafe {
        luaL_checklstring(l, 1, &mut 0);
        let (new_vm, has_limits) = with_tasks(l, |tasks| {
            (tasks.new_child.clone(), tasks.limiter.has_limits())
        });
        let own_stop = own_stop(l);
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
        // Before the VM is there, so that Luau stops it whatever happens.
        const { assert!(align_of::<Rc<Child>>() <= 8, "Luau aligns to 8 bytes") };
        let handle = lua_newuserdatadtor(l, size_of::<Rc<Child>>(), Some(stop_child));
        let child = Rc::new(Child::default());
        handle.cast::<Rc<Child>>().write(child.clone());
        with_tasks(l, |tasks| tasks.children.add(child.clone()));

        match start(new_vm, script, path, own_stop.as_deref(), &child) {
            Ok(names) => push(l, &names),
            Err(failure) => {
                // Now, and not when Luau collects it: the module can have started something.
                child.stop();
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
            let name = c"function of another VM".as_ptr();
            lua_pushcclosurek(l, Some(call), name, 2, Some(finish_wait_for_call));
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

/// Returns the names of the module's functions once it is loaded. Whenever there is a thread then, `child` has it. `own_stop` is that of the VM that waits for
/// this, if it has one.
fn start(
    new_vm: NewVm,
    script: CString,
    path: Vec<u8>,
    own_stop: Option<&StopSwitch>,
    child: &Child,
) -> Result<Values, Failure> {
    let requests = Arc::new(Queue::new());
    let requests_of_thread = requests.clone();
    let (ready, names) = mpsc::channel();
    // Only the thread keeps this, so that there is an end to wait for if it ends without a word.
    let ready = Arc::new(ready);
    let ready_if_running = Arc::downgrade(&ready);
    let stop = Arc::new(StopSwitch::default());
    let stop_of_thread = stop.clone();
    let ready_of_vm = ready.clone();
    let run_vm = move || {
        let ready = ready_of_vm;
        let parent = Parent {
            requests: requests_of_thread,
            ready: (*ready).clone(),
            stop: stop_of_thread.clone(),
        };
        // After `create` nobody hears it, but then it was reported.
        let refuse = |error: Error| drop(ready.send(Err(error.into())));
        match new_vm() {
            Ok(mut vm) => {
                let result = vm.run_as_child(&script, &path, parent, &stop_of_thread);
                result.unwrap_or_else(refuse);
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
    if let Some(own_stop) = own_stop {
        own_stop.add_child(&stop);
    }
    child.0.replace(Some(Running {
        requests,
        stop,
        thread,
    }));
    let wait = || {
        let names = names.recv();
        names.unwrap_or_else(|_| Err("the other VM has ended".into()))
    };
    let Some(own_stop) = own_stop else {
        return wait();
    };
    let wake = move || {
        if let Some(ready) = ready_if_running.upgrade() {
            let _ = ready.send(Err("this VM has to end".into()));
        }
    };
    own_stop.while_held_up(wake, wait)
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
                // Rust has shown the panic, if there was one.
                let ending = thread.join();
                drop(ending);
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
            let own_stop = own_stop(l);
            let is_needed = || goes_on(&own_stop) && !requests.is_closed();
            let arguments = match Values::read(l, 1, &is_needed) {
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
    // SAFETY: as above, and there is room for a few values.
    unsafe {
        push_text(l, path);
        lua_setfield(l, LUA_GLOBALSINDEX, c"path".as_ptr());
        for (name, function) in [
            (c"ready", function(ready)),
            (c"refuse", function(refuse)),
            (c"next_call", next_call),
            (c"arguments_of", function(arguments_of)),
            (c"answer", function(answer)),
            (c"fail", function(fail)),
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

/// What stops the VM of this call, if another has created it.
///
/// # Safety
/// `l` must be running a call.
unsafe fn own_stop(l: *mut lua_State) -> Option<Arc<StopSwitch>> {
    // SAFETY: as above.
    unsafe {
        with_tasks(l, |tasks| {
            tasks.parent.as_ref().map(|parent| parent.stop.clone())
        })
    }
}

/// Whether the VM of this [`own_stop`] was not told to end.
fn goes_on(own_stop: &Option<Arc<StopSwitch>>) -> bool {
    !own_stop.as_ref().is_some_and(|stop| stop.was_used())
}

/// `ready(names)`
unsafe extern "C-unwind" fn ready(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        if lua_type(l, 1) != LUA_TTABLE {
            raise(l, "the names must be in a table");
        }
        let parent = parent_of(l);
        let names =
            Values::read(l, 1, &|| !parent.stop.was_used()).map_err(|_| CannotCopy::TEXT.into());
        // `create` hears only the first one.
        let _ = parent.ready.send(names);
        0
    })
}

/// `refuse(problem)`
unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let _ = parent_of(l).ready.send(Err(text_argument(l, 1)));
        0
    })
}

/// A call, for `child.luau`. Luau drops it if nothing goes on with it, and then the caller gets an error.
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

    /// Tells whether a copy for this call still has a use.
    ///
    /// # Safety
    /// `l` must be running a call.
    unsafe fn is_needed(&self, l: *mut lua_State) -> impl Fn() -> bool {
        // SAFETY: as above.
        let own_stop = unsafe { own_stop(l) };
        move || self.is_wanted() && goes_on(&own_stop)
    }
}

/// `next_call()` waits until there is a call, and returns the first one and the place of its function. Returns nothing if there is none any more when it has its turn, or
/// the VM has to end.
unsafe extern "C-unwind" fn next_call(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let parent = parent_of(l);
        wait_for_call(
            l,
            Box::pin(async move {
                poll_fn(|context| {
                    let has_to_end = parent.stop.poll_stop(context);
                    if has_to_end || parent.requests.poll_waiting(context) {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                })
                .await;
                let finish: Finish = Box::new(move |state| {
                    // Only now, because other tasks can have their turn between the two. Until then the caller can take it back.
                    let request = parent.requests.take();
                    state.return_pushed(|l| push_request(l, request))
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
unsafe fn push_request(l: *mut lua_State, request: Option<Request>) -> c_int {
    let Some(request) = request else { return 0 };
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

/// The first argument.
///
/// # Safety
/// `l` must be running a call. The result must not be used once that has ended.
unsafe fn accepted_call<'a>(l: *mut lua_State) -> &'a AcceptedCall {
    // SAFETY: as above, and only `push_request` makes something with this tag.
    unsafe {
        let call = lua_touserdatatagged(l, 1, CALL).cast::<AcceptedCall>();
        call.as_ref().unwrap_or_else(|| raise(l, "this is no call"))
    }
}

/// `arguments_of(call)` returns them, once. It is an error if the caller has stopped waiting, and then the function must not run.
unsafe extern "C-unwind" fn arguments_of(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l);
        let is_needed = call.is_needed(l);
        let arguments = call.arguments.take();
        let count = arguments.and_then(|arguments| arguments.push(l, &is_needed).ok());
        match count {
            // It can have stopped during the last value.
            Some(count) if is_needed() => count,
            _ => raise_cannot_copy(l),
        }
    })
}

/// `answer(call, ...)`
unsafe extern "C-unwind" fn answer(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l);
        if !call.is_wanted() {
            return 0;
        }
        // The caller gets this error, for which the line here means nothing.
        let results =
            Values::read(l, 2, &call.is_needed(l)).unwrap_or_else(|_| raise_cannot_copy(l));
        send_answer(call, Ok(results));
        0
    })
}

/// `fail(call, problem)`, with any error.
unsafe extern "C-unwind" fn fail(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau.
    abort_on_panic(|| unsafe {
        let call = accepted_call(l);
        if call.is_wanted() {
            let problem = text_of_error(l, 2);
            // Lute's words.
            let problem = problem.unwrap_or_else(|| "cross-VM call failed".into());
            send_answer(call, Err(problem));
        }
        0
    })
}

fn send_answer(call: &AcceptedCall, answer: Answer) {
    if let Some(caller) = call.answer.take() {
        // The caller can have stopped waiting.
        let _ = caller.send(answer);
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
        let own_stop = own_stop(l);
        let count = values.push(l, &|| goes_on(&own_stop));
        count.unwrap_or_else(|_| raise_cannot_copy(l))
    }
}

/// Without a line, because the call is one of `child.luau`, or ended long ago.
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
