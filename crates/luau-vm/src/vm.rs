use std::{
    ffi::{CStr, c_char, c_int},
    marker::PhantomData,
    ptr,
    rc::Rc,
    sync::Arc,
    thread,
    time::Duration,
};

use luau_sys::*;

use crate::{
    integer::add_types,
    limits::{Limiter, Limits},
    object::{self, forget_methods},
    permissions::Permissions,
    require::{Files, Module, Navigator, push_require},
    run_end::{MUST_END, RunEnd},
    state::{
        NativeFunction, PRINT, Returned, State, abort_on_panic, async_c_function, c_function,
        set_function, text_at,
    },
    tasks::{self, Tasks},
    typed::{Arguments, AsyncFunction, Function, call},
    worker::{Outcome, WorkerLimits, Workers},
};

/// One Luau VM, for one thread.
pub struct Vm {
    main: *mut lua_State,
    /// In an `Rc` for its fixed address, which Luau has.
    limiter: Rc<Limiter>,
    /// From a `Box`, or null. `require` uses it for as long as the VM is open. Not a `Box` here, because
    /// moving the VM would move that too, and Rust then takes the pointer that Luau has as no longer valid.
    navigator: *mut Navigator,
    /// From a `Box`, for the same reason. The functions that wait use it.
    tasks: *mut Tasks,
    /// The run of each script is below this, and that of a worker ends with it.
    end_above: Option<RunEnd>,
}

/// Why something could not be done in the VM.
pub type Error = String;

impl Vm {
    /// How many bytes of stack a thread needs for [`Self::run`]. With less, a script can end the process.
    ///
    /// Source as deeply nested as Luau allows takes 1.7 MB on Windows and 1.2 MB on Linux. Modules that
    /// load each other take up to 0.4 MB more.
    pub const STACK_SIZE: usize = 3 << 20;

    /// A VM with Luau's own libraries, which scripts cannot change.
    ///
    /// It compiles each script to native code before it runs. What Luau cannot compile, such as
    /// everything on an x86-64 processor without AVX, its interpreter runs.
    pub fn new() -> Result<Self, Error> {
        Self::without_native_code()?.with_native_code()
    }

    /// Like [`new`](Self::new), but the interpreter runs everything. A large script starts sooner,
    /// and a busy one takes longer.
    pub fn without_native_code() -> Result<Self, Error> {
        let limiter = Rc::new(Limiter::new());
        // SAFETY: the `Rc` keeps the limiter in place, and the VM drops it after the state is closed.
        let l = unsafe { limiter.new_state() };
        if l.is_null() {
            return Err("not enough memory".into());
        }
        let tasks = Box::into_raw(Box::new(Tasks::new(limiter.clone())));
        let vm = Self {
            main: l,
            limiter,
            navigator: ptr::null_mut(),
            tasks,
            end_above: None,
        };
        // SAFETY: the VM is open and idle, and `l` is running a protected call.
        unsafe {
            vm.limiter.attach(vm.main);
            protect(l, |l| {
                object::prepare(l);
                luaL_openlibs(l);
                set_function(l, LUA_GLOBALSINDEX, c"print", PRINT);
                tasks::install(l, vm.tasks);
                luaL_sandbox(l);
            })?;
        }
        Ok(vm)
    }

    /// Whether Luau can make native code on this machine.
    pub fn supports_native_code() -> bool {
        // SAFETY: it only looks at the processor.
        unsafe { luau_codegen_supported() != 0 }
    }

    fn with_native_code(self) -> Result<Self, Error> {
        // SAFETY: the VM is open, and owning it means it is idle. `l` is running a protected call.
        unsafe {
            protect(self.main, |l| {
                if Self::supports_native_code() {
                    luau_codegen_create(l);
                }
            })?;
        }
        Ok(self)
    }

    /// Limits every script that runs from now on. Without this, there is no limit.
    ///
    /// ```
    /// use std::time::Duration;
    ///
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.limit(luau_vm::Limits {
    ///     time: Some(Duration::from_millis(20)),
    ///     memory: Some(64 << 20),
    /// });
    /// let error = vm.run(c"=example", b"while true do pcall(error) end").unwrap_err();
    /// assert_eq!(error, "example:1: the script takes longer than its limit of 20ms");
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    ///
    /// A script that goes over a limit is stopped at its next loop turn, call or return, and cannot
    /// catch that. An error handler or metamethod in Rust may still run before. Destructors in Rust
    /// run. The VM can then run the next script. A script that ends by itself, but after its time, is
    /// an error too, although it ran to its end.
    ///
    /// Another thread watches the time, so a script can go on for as long as the operating system
    /// takes to wake that.
    ///
    /// The limits are no wall around hostile scripts. A Rust function runs to its end before the
    /// script stops, and so does one of Luau's own, which can take many seconds. What the
    /// limits leave out is in `requirements/features/018-keep-a-script-within-limits.feature`.
    pub fn limit(&mut self, limits: Limits) {
        // SAFETY: the VM is open, and its main state is attached.
        unsafe { self.limiter.set_limits(limits) };
    }

    /// Gives every script that runs from now on an ordinary Rust function as a global.
    ///
    /// ```
    /// fn copies(text: &str, count: u32) -> String {
    ///     text.repeat(count as usize)
    /// }
    ///
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.offer(c"copies", copies)?;
    /// vm.run(c"=example", br#"assert(copies("ab", 3) == "ababab")"#)?;
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    ///
    /// The function takes up to 8 arguments, of these types:
    ///
    /// - `f64`, `bool`, `&str`, `&[u8]`, and whole numbers of up to 64 bits
    /// - `&T`, `&mut T` and `Object<T>` for a type `T` of your own: [`Object`](crate::Object) says how scripts hold one
    /// - [`Item`](crate::Item) for a type that the script chooses, [`Key`](crate::Key) for an `Item` that the function
    ///   compares, and [`Anything`](crate::Anything) for a value that it only takes
    ///
    /// A script that passes something else gets an error.
    ///
    /// The function returns one of these:
    ///
    /// - nothing, `f64`, `bool`, `String`, `Vec<u8>`, a `&str` or `&[u8]` from its arguments, a whole number, a `Vec` of
    ///   `String` or `Vec<u8>`, an `Object<T>`, or an `Item`
    /// - a pair of any of these, also of pairs, whose results follow each other: `((1.0, 2.0), 3.0)` gives three
    /// - an `Option` of any of these: all results of what is inside, or one `nil` for `None`, also in place of a pair
    /// - a `Result` of any of these and an error that implements [`ErrorCode`](crate::ErrorCode)
    ///
    /// The script gets an error for an `Err`, and for a panic. When Rust itself runs out of memory, the process ends.
    ///
    /// A closure must name the types of its arguments, and cannot return a `&str`: only a `fn` can.
    ///
    /// In scripts, `u64` and `i64` are types of their own that keep every digit. The other whole
    /// numbers are numbers there, and a `usize` or `isize` beyond 2^53 is an error. Whole numbers of
    /// 128 bits do not compile:
    ///
    /// ```compile_fail,E0277
    /// # let mut vm = luau_vm::Vm::new().unwrap();
    /// vm.offer(c"largest", || u128::MAX);
    /// ```
    ///
    /// A text is only there during the call:
    ///
    /// ```compile_fail
    /// # let mut vm = luau_vm::Vm::new().unwrap();
    /// fn keep(text: &'static str) {}
    /// vm.offer(c"keep", keep);
    /// ```
    ///
    /// The function cannot capture anything. Do not give it the name of one of Luau's own, such as
    /// `type`: scripts may still get that one. [`register`](Self::register) has the
    /// same rules.
    pub fn offer<F, A, R>(&mut self, name: &CStr, function: F) -> Result<(), Error>
    where
        F: for<'call> Function<'call, A, R> + 'static,
        A: Arguments,
    {
        if <F as Function<'static, A, R>>::NEEDS_INTEGER_TYPES {
            self.add_integer_types()?;
        }
        self.register(name, move |state| call(&function, state))
    }

    fn add_integer_types(&mut self) -> Result<(), Error> {
        // SAFETY: the VM is open, and `&mut self` means it is idle. `l` is running a protected
        // call, on a stack with nothing else on it.
        unsafe { protect(self.main, |l| add_types(l)) }
    }

    /// Like [`offer`](Self::offer), for an `async` function. The coroutine that calls it waits until it has finished, and
    /// the others go on.
    ///
    /// ```
    /// # use std::time::Duration;
    /// async fn brew(milliseconds: f64, what: &str) -> String {
    ///     tokio::time::sleep(Duration::from_millis(milliseconds as u64)).await;
    ///     format!("{what} is ready")
    /// }
    ///
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.offer_async(c"brew", brew)?;
    /// vm.run(c"=example", br#"assert(brew(3, "tea") == "tea is ready")"#)?;
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    ///
    /// It runs on the thread of the VM, in a tokio runtime with everything that the program has enabled in tokio. So it
    /// must not block that thread: `tokio::task::spawn_blocking` is for what does. A text that it gets stays in the memory of the VM
    /// until the call is over. What it returns must be its own, such as a `String` and not a `&str`. It can borrow a `&str` or
    /// a `&[u8]`, but it cannot take a type of the program: no [`Object`](crate::Object), and no `&T` or `&mut T` of one.
    ///
    /// A script always waits for it, so others can have their turn before it gets the result, even if that is there at once. If the script ends or closes the coroutine
    /// before that, the future is dropped. If it tries to resume the coroutine by other means, that is an error
    /// where it tries, and the call goes on.
    ///
    /// A metamethod, the function given to `table.sort` or `string.gsub`, and a module while it loads cannot wait. A call from
    /// there is an error. A `pcall` around the call changes nothing about that, and is no hindrance elsewhere.
    pub fn offer_async<F, A, R>(&mut self, name: &CStr, function: F) -> Result<(), Error>
    where
        F: AsyncFunction<A, R> + 'static,
    {
        if F::NEEDS_INTEGER_TYPES {
            self.add_integer_types()?;
        }
        // SAFETY: `native_async_function` makes one that is sound to call from any script.
        unsafe { self.set_global_function(name, native_async_function(function)) }
    }

    /// Gives every script that runs from now on a global function that reads its arguments itself.
    ///
    /// Do not take the name of one of Luau's own, such as `type`: scripts may still get that one.
    ///
    /// A panic in it ends the process. It cannot capture anything, so that a call to it goes
    /// straight to its code:
    ///
    /// ```compile_fail
    /// # let mut vm = luau_vm::Vm::new().unwrap();
    /// let captured = 1.0;
    /// vm.register(c"get", move |state| state.return_number(captured));
    /// ```
    pub fn register<F>(&mut self, name: &CStr, function: F) -> Result<(), Error>
    where
        F: for<'call> Fn(State<'call>) -> Returned<'call> + 'static,
    {
        // SAFETY: `c_function` makes one that is sound to call from any script.
        unsafe { self.set_global_function(name, c_function(function)) }
    }

    /// Sets a global function. Not part of `register`, so that the program has this code once and not
    /// for every function.
    ///
    /// # Safety
    /// `function` must be sound to call from any script.
    unsafe fn set_global_function(
        &mut self,
        name: &CStr,
        function: NativeFunction,
    ) -> Result<(), Error> {
        // SAFETY: as above. `l` is running a protected call, and has room for two values.
        unsafe { self.change_globals(|l| set_function(l, LUA_GLOBALSINDEX, name, function)) }
    }

    /// # Safety
    /// `change` must be sound for a state that runs a protected call.
    unsafe fn change_globals(&mut self, change: impl Fn(*mut lua_State)) -> Result<(), Error> {
        // SAFETY: the VM is open, and `&mut self` means it is idle. `l` is running a protected call.
        unsafe {
            let result = protect(self.main, |l| {
                lua_setreadonly(l, LUA_GLOBALSINDEX, 0);
                change(l);
            });
            // Setting the flag never raises, while clearing it can.
            lua_setreadonly(self.main, LUA_GLOBALSINDEX, 1);
            result
        }
    }

    /// Gives every script that runs from now on `require`, which loads other Luau files by Luau's
    /// own rules, and these modules of Rust functions. Only a script whose name starts with `@` can
    /// use it: what follows is its path.
    ///
    /// If several modules have the same name, scripts get them as one, and so with the modules inside them. Each
    /// changes those before it: its functions take the place of theirs, and to read a name that it
    /// [refuses](Module::refused) is an error with its reason. So a host can take a generated module, and decide on
    /// some functions itself.
    ///
    /// The permissions are for `modules`, and for the files that [`Files::module_to_allow`] names. Loading any other
    /// Luau file needs none. What the host gives with [`offer`](Self::offer) or [`register`](Self::register) is for every
    /// script.
    ///
    /// Each VM can try this once. If that fails, such as for too little memory, it stays without
    /// `require`. A second call returns an error, and changes nothing.
    pub fn add_require(
        &mut self,
        files: impl Files + 'static,
        modules: &'static [Module],
        permissions: impl Permissions + 'static,
    ) -> Result<(), Error> {
        if !self.navigator.is_null() {
            return Err("`add_require` was called before, and works once for each VM".into());
        }
        self.navigator = Box::into_raw(Box::new(Navigator::new(
            Box::new(files),
            modules,
            Rc::new(permissions),
        )));
        let navigator = self.navigator;
        // SAFETY: `l` is running a protected call. The navigator is dropped after the VM is closed.
        unsafe {
            self.change_globals(|l| {
                push_require(l, navigator);
                lua_setfield(l, LUA_GLOBALSINDEX, c"require".as_ptr());
            })
        }
    }

    /// Lets scripts run modules on threads of their own, with [`worker_functions`](crate::worker_functions). Each gets a new VM, which
    /// `new_vm` makes on that thread, with everything that its scripts may use.
    ///
    /// The function that makes the first VM can serve as `new_vm` too, so that workers have the same as the script that starts them:
    ///
    /// ```
    /// use luau_vm::{Error, Vm, WorkerLimits};
    ///
    /// fn new_vm() -> Result<Vm, Error> {
    ///     let mut vm = Vm::new()?;
    ///     // Here also give it `require`, with a module of `worker_functions()`: see `add_require`.
    ///     vm.add_workers(WorkerLimits::default(), new_vm);
    ///     Ok(vm)
    /// }
    /// # new_vm()?;
    /// # Ok::<(), Error>(())
    /// ```
    ///
    /// The script shares `limits` with all of its workers, and with those that they start. What the VM of a worker has got for that is not used.
    ///
    /// To call it again changes both for the next scripts. Workers that are [still there](Self::count_workers) go on counting.
    ///
    /// A panic in `new_vm` is an error for the script.
    pub fn add_workers(
        &mut self,
        limits: WorkerLimits,
        new_vm: impl Fn() -> Result<Self, Error> + Send + Sync + 'static,
    ) {
        let new_vm = Arc::new(new_vm);
        match &mut self.tasks().workers {
            Some(workers) => workers.change(new_vm, limits),
            none => *none = Some(Workers::new(new_vm, limits)),
        }
    }

    /// How many workers of scripts that this VM has run are still there. [`run`](Self::run) returns when the script is over, but a worker can be
    /// in a function of Rust that has not returned, which nothing can stop. It has been told to end, nothing takes its results any more, and it
    /// counts for the [limits](WorkerLimits) until its thread has ended.
    pub fn count_workers(&mut self) -> usize {
        let workers = self.tasks().workers.as_ref();
        workers.map_or(0, |workers| workers.scope.count())
    }

    /// Waits until [none is left](Self::count_workers), but not longer than this. Returns whether that is so. What such a worker uses, such as a
    /// library, must stay until then.
    pub fn wait_for_workers(&mut self, time: Duration) -> bool {
        let workers = self.tasks().workers.as_ref();
        workers.is_none_or(|workers| workers.scope.wait_for_all(time))
    }

    /// Ends every script that runs from now on when `end` is over, wherever it is. A script that starts later fails at once. The same `end` can be for
    /// several VMs. If the VM is that of a worker, this ends only that. It ends with its script all the same.
    pub fn end_with(&mut self, end: &RunEnd) {
        self.end_above = Some(end.clone());
    }

    pub(crate) fn tasks(&mut self) -> &mut Tasks {
        // SAFETY: it lives as long as the VM, which is idle, so nothing else is using it.
        unsafe { &mut *self.tasks }
    }

    /// Calls `report` with each error that ends a task but not the script, when it happens. Without this, they go to stderr. A
    /// panic in `report` ends the process. A worker has the one of its own VM.
    ///
    /// ```
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.report_failed_tasks(|error| println!("a task failed: {error}"));
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    pub fn report_failed_tasks(&mut self, report: impl Fn(&str) + 'static) {
        self.tasks().report = Rc::new(report);
    }

    /// Runs a script with globals and modules of its own, until neither it nor anything that it started has something left to do. What a function of
    /// Rust does on another thread can outlast that. So can the thread of a worker, if such a function blocks it: see
    /// [`wait_for_workers`](Self::wait_for_workers), which knows of those threads only.
    ///
    /// An error that nothing in the script catches ends it. It still runs what it left for its end, until that waits. Its tasks
    /// just stop where they wait, and what they left for their end does not run.
    ///
    /// An error that nothing in a task catches ends only that task. It is [reported](Self::report_failed_tasks), and the
    /// script and its other tasks go on. The result is an error then too.
    ///
    /// On a thread of tokio, a script fails when an `async` function that it called is to start, or when all
    /// that is left of it waits for a time, because tokio cannot wait inside itself.
    /// `tokio::task::spawn_blocking` is refused too: we cannot tell it from async code, and by default its threads have too little stack. Such a program calls this on a thread of its own.
    ///
    /// Luau shows a `name` that starts with `=` or `@` as it is, without that sign.
    ///
    /// Give the thread [`Self::STACK_SIZE`] of stack.
    ///
    /// Returns an error if the thread is panicking.
    pub fn run(&mut self, name: &CStr, source: &[u8]) -> Result<(), Error> {
        // SAFETY: it adds nothing.
        unsafe { self.run_with(name, source, |_| ()) }
    }

    /// As [`Self::run`], but `add_globals` first gives the script globals that the modules it loads do not see.
    ///
    /// # Safety
    /// `add_globals` must be sound for a new state that runs a protected call.
    pub(crate) unsafe fn run_with(
        &mut self,
        name: &CStr,
        source: &[u8],
        add_globals: impl FnMut(*mut lua_State),
    ) -> Result<(), Error> {
        if thread::panicking() {
            return Err("cannot run a script while the thread is panicking".into());
        }
        let end_above = self.end_above.clone();
        let tasks = self.tasks();
        if tasks.serving.is_some() {
            // A worker has those that it got from whoever started it, and ends with what its own VM was given too.
            if let Some(above) = end_above {
                above.end_also(&tasks.end);
            }
        } else {
            let new_end = end_above.map_or_else(RunEnd::new, |above| above.below());
            // Not those before, which a worker that has outlived its script can still have.
            tasks.outcome = Arc::new(Outcome::new(new_end.clone()));
            tasks.end = new_end;
        }
        let end = tasks.end.clone();
        if end.is_over() {
            // Before it compiles anything, which nothing can stop.
            return Err(MUST_END.into());
        }
        // SAFETY: the VM is open, and `&mut self` means it is idle. `run_script` has Luau catch all errors. `add_globals` is as above.
        unsafe {
            self.limiter
                .within(&end, || self.run_script(name, source, add_globals, &end))
        }
    }

    /// # Safety
    /// The VM must be open and idle, and `add_globals` as for [`run_with`](Self::run_with). Call this from within
    /// [`Limiter::within`].
    unsafe fn run_script(
        &self,
        name: &CStr,
        source: &[u8],
        add_globals: impl FnMut(*mut lua_State),
        end: &RunEnd,
    ) -> Result<(), Error> {
        let mut script = ptr::null_mut();
        let mut reference = 0;
        // SAFETY: as above. `reference` keeps the script alive, which is new. `protect` gets an idle state each time.
        unsafe {
            protect(self.main, |main| {
                // Modules are kept for the VM, and this script must not find what others did to them.
                self.forget_modules(main);
                // A script can replace the globals of the state it runs on, so none runs on `main`.
                script = lua_newthread(main);
                reference = lua_ref(main, -1);
            })?;
            self.limiter.start_script(script);
            let result = load_script(self.main, script, name, source, add_globals, end)
                .and_then(|()| tasks::run(self.main, script));
            self.limiter.end_script(end);
            lua_unref(self.main, reference);
            if self.limiter.was_stopped() {
                // Before `Limiter::within` collects, so that what its modules hold is released too.
                protect(self.main, |main| self.forget_modules(main))?;
            }
            result
        }
    }

    /// # Safety
    /// `main` must be the main state, running a protected call.
    unsafe fn forget_modules(&self, main: *mut lua_State) {
        if !self.navigator.is_null() {
            // SAFETY: as above.
            unsafe {
                luarequire_clearcache(main);
                forget_methods(main);
            }
        }
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        self.limiter.detach();
        // SAFETY: the VM is open, and nobody can use it after this. Then nobody can use the
        // navigator and the tasks either, which came from a `Box`.
        unsafe {
            lua_close(self.main);
            if !self.navigator.is_null() {
                drop(Box::from_raw(self.navigator));
            }
            drop(Box::from_raw(self.tasks));
        }
    }
}

/// A Rust function with the name that scripts know it by, for a [`Module`].
pub struct Offer {
    pub(crate) name: &'static CStr,
    /// Any script may call it.
    pub(crate) function: NativeFunction,
    pub(crate) needs_integer_types: bool,
    /// A function can only capture values without a size, but even such a value can be for this thread only.
    this_thread: PhantomData<*const ()>,
}

impl Offer {
    /// Takes the functions that [`Vm::offer`] takes.
    pub fn new<F, A, R>(name: &'static CStr, function: F) -> Self
    where
        F: for<'call> Function<'call, A, R> + 'static,
        A: Arguments,
    {
        let native = c_function(move |state: State<'_>| call(&function, state));
        let needs_integer_types = <F as Function<'static, A, R>>::NEEDS_INTEGER_TYPES;
        // SAFETY: `c_function` makes one that is sound to call from any script.
        unsafe { Self::from_native_function(name, native, needs_integer_types) }
    }

    /// Takes the functions that [`Vm::offer_async`] takes.
    pub fn new_async<F, A, R>(name: &'static CStr, function: F) -> Self
    where
        F: AsyncFunction<A, R> + 'static,
    {
        let native = native_async_function(function);
        // SAFETY: `native_async_function` makes one that is sound to call from any script.
        unsafe { Self::from_native_function(name, native, F::NEEDS_INTEGER_TYPES) }
    }

    /// For a function that returns no integer.
    ///
    /// # Safety
    /// It must be sound to call it from any script.
    pub(crate) unsafe fn without_integers(name: &'static CStr, function: NativeFunction) -> Self {
        // SAFETY: as above.
        unsafe { Self::from_native_function(name, function, false) }
    }

    /// # Safety
    /// It must be sound to call the function from any script.
    unsafe fn from_native_function(
        name: &'static CStr,
        function: NativeFunction,
        needs_integer_types: bool,
    ) -> Self {
        Self {
            name,
            function,
            needs_integer_types,
            this_thread: PhantomData,
        }
    }
}

/// One that is sound to call from any script.
fn native_async_function<F, A, R>(function: F) -> NativeFunction
where
    F: AsyncFunction<A, R> + 'static,
{
    async_c_function(move |state: &State<'_>| {
        // SAFETY: the C function gives this to `wait_for_call`.
        unsafe { function.prepare(state) }
    })
}

/// Runs `body` with an empty stack, in a call where Luau catches the errors of `l`, so that none can escape.
///
/// # Safety
/// `l` must be alive, and not running anything.
pub(crate) unsafe fn protect<F: FnMut(*mut lua_State)>(
    l: *mut lua_State,
    mut body: F,
) -> Result<(), Error> {
    unsafe extern "C-unwind" fn run_body<F: FnMut(*mut lua_State)>(l: *mut lua_State) -> c_int {
        // SAFETY: this is the `body` below, which is not used until this call ends.
        let body = unsafe { &mut *lua_touserdata(l, 1).cast::<F>() };
        // SAFETY: `l` is running this call. The body gets an empty stack.
        unsafe { lua_settop(l, 0) };
        abort_on_panic(|| body(l));
        0
    }

    // SAFETY: `l` can start a call, and a failed one leaves its error on top.
    unsafe {
        if lua_cpcall(l, Some(run_body::<F>), (&raw mut body).cast()) == LUA_OK {
            return Ok(());
        }
        // Making a text of another value could raise, and nothing here would catch it.
        let error = match lua_type(l, -1) {
            LUA_TSTRING => text_at(l, -1),
            _ => "error in error handling".into(),
        };
        lua_settop(l, 0);
        Err(error)
    }
}

/// Leaves the script on top of its state as a function.
///
/// # Safety
/// `main` must be the idle main state of the VM, and `script` a new one. `add_globals` as for [`Vm::run_with`].
unsafe fn load_script(
    main: *mut lua_State,
    script: *mut lua_State,
    name: &CStr,
    source: &[u8],
    mut add_globals: impl FnMut(*mut lua_State),
    end: &RunEnd,
) -> Result<(), Error> {
    // SAFETY: as above, and each has room for the few values pushed here. The function is on `main` for a moment, because a
    // protected call leaves nothing on its own state.
    unsafe {
        protect(script, |l| {
            luaL_sandboxthread(l);
            add_globals(l);
            let is_loaded = load_source(l, name, source);
            // Then the script stops as it begins. Compiling can take longer than its time.
            end.end_if_past_deadline();
            if !is_loaded {
                lua_error(l);
            }
            lua_xmove(l, main, 1);
        })?;
        lua_xmove(main, script, 1);
    }
    Ok(())
}

/// Leaves the script on top as a function, or returns `false` and leaves what is wrong with it.
///
/// # Safety
/// `l` must have room for one value, and must be in a protected call.
pub(crate) unsafe fn load_source(l: *mut lua_State, name: &CStr, source: &[u8]) -> bool {
    // SAFETY: as above.
    unsafe {
        let Some(bytecode) = Bytecode::compile(source) else {
            lua_pushstring(l, c"not enough memory".as_ptr());
            return false;
        };
        let is_loaded = luau_load(l, name.as_ptr(), bytecode.data, bytecode.size, 0) == LUA_OK;
        if is_loaded {
            // Does nothing in a VM without native code.
            luau_codegen_compile(l, -1);
        }
        is_loaded
    }
}

struct Bytecode {
    data: *mut c_char,
    size: usize,
}

impl Bytecode {
    /// A mistake in the source is found by `luau_load`, in the bytecode. `None` if there is not enough memory.
    ///
    /// # Safety
    /// Must be in a protected call: the compiler throws when it is out of memory.
    unsafe fn compile(source: &[u8]) -> Option<Self> {
        let mut size = 0;
        // SAFETY: the pointers are valid, and null means the default options.
        let data = unsafe {
            luau_compile(
                source.as_ptr().cast(),
                source.len(),
                ptr::null_mut(),
                &mut size,
            )
        };
        if data.is_null() {
            None
        } else {
            Some(Self { data, size })
        }
    }
}

impl Drop for Bytecode {
    fn drop(&mut self) {
        // SAFETY: `luau_compile` allocated it for us.
        unsafe { free(self.data.cast()) };
    }
}
