use std::{
    ffi::{CStr, c_char, c_int},
    marker::PhantomData,
    mem, ptr,
    rc::Rc,
    sync::Arc,
    thread,
};

use luau_sys::*;

use crate::{
    child::{self, EndingVms, Parent},
    integer::add_types,
    limits::{Limiter, Limits},
    loaded,
    native::{NativeOffer, SharedThreads},
    object::{self, forget_methods},
    permissions::Permissions,
    require::{Files, Module, Navigator, keep_navigator, push_require},
    state::{
        NO_MEMORY, NativeFunction, Returned, State, abort_on_panic, async_c_function, c_function,
        set_function, text_at, try_copy_text,
    },
    stop::StopHandle,
    tasks::{self, Tasks},
    typed::{Arguments, AsyncFunction, Function, call},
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
        Self::create(Self::supports_native_code())
    }

    /// Like [`new`](Self::new), but the interpreter runs everything. A large script starts sooner,
    /// and a busy one takes longer.
    pub fn without_native_code() -> Result<Self, Error> {
        Self::create(false)
    }

    fn create(makes_native_code: bool) -> Result<Self, Error> {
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
        };
        // SAFETY: the VM is open and idle, and `l` is running a protected call.
        unsafe {
            vm.limiter.attach(vm.main);
            protect(l, |l| {
                object::prepare(l);
                luaL_openlibs(l);
                // As in Lute, scripts have neither.
                for name in [c"getfenv", c"setfenv"] {
                    lua_pushnil(l);
                    lua_rawsetfield(l, LUA_GLOBALSINDEX, name.as_ptr());
                }
                tasks::install(l, vm.tasks);
                luaL_sandbox(l);
                if makes_native_code {
                    luau_codegen_create(l);
                }
            })?;
        }
        Ok(vm)
    }

    /// Whether Luau can make native code on this machine.
    pub fn supports_native_code() -> bool {
        // SAFETY: it only looks at the processor.
        unsafe { luau_codegen_supported() != 0 }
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
    ///     ..luau_vm::Limits::default()
    /// });
    /// let error = vm.run(c"=example", b"while true do pcall(error) end").unwrap_err();
    /// assert_eq!(error, "example:1: the script takes longer than its limit of 20ms");
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    ///
    /// A script that goes over a limit is stopped at its next loop turn, call or return, and cannot
    /// catch that. No function starts for it any more, also not as an error handler or a
    /// metamethod. What already runs goes on to such a place, and can until then still do what
    /// Luau's compiler turns into instructions that are no call, such as `rawset`. Destructors in Rust run. The VM can then run the next script. A script that ends
    /// by itself, but after its time, is an error too, although it ran to its end.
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

    /// Native functions that this VM calls on other threads take only these, together with those of all VMs that share them. Calls that
    /// find none free wait without one. The VMs of `vm.create` do not share them.
    pub fn share_threads(&mut self, threads: SharedThreads) {
        // SAFETY: the tasks live as long as the VM, which is idle, so nothing else is using them.
        unsafe { (*self.tasks).shared_threads = Some(threads) };
    }

    /// What native modules get when they ask for a function of `neoc`, as `neoc_module::Module::from_neoc` does. A module that wants one
    /// that is not here does not load. There are none by default.
    ///
    /// A program links only what it names here: [`NativeOffer`] says more. The VMs of `vm.create` get what their own `new_vm` offers.
    ///
    /// ```
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.offer_to_native_modules(luau_vm::NativeOffer::TASKS);
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    pub fn offer_to_native_modules(&mut self, functions: &'static [NativeOffer]) {
        // SAFETY: as in `share_threads`.
        unsafe { (*self.tasks).native_offers = functions };
    }

    /// To end the script of this VM from another thread, also one that never ends by itself.
    ///
    /// ```
    /// # use std::{thread, time::Duration};
    /// let mut vm = luau_vm::Vm::new()?;
    /// let handle = vm.stop_handle();
    /// thread::spawn(move || {
    ///     thread::sleep(Duration::from_millis(50));
    ///     handle.stop();
    /// });
    /// let error = vm.run(c"=app", b"while true do end").unwrap_err();
    /// assert_eq!(error, "app:1: the host has stopped the script");
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    ///
    /// Like [limits](Self::limit), this has scripts get an error if they want to create a VM: that would not end with this one.
    pub fn stop_handle(&self) -> StopHandle {
        // SAFETY: the VM is open, and its main state is attached.
        unsafe { self.limiter.stop_handle() }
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
    /// - an `Option` of any of these, where a script passes `nil` or nothing for `None`
    /// - `Vec<&str>` and `Vec<&[u8]>`, where a script passes a list, also in an `Option`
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
    /// A closure must name the types of its arguments, and cannot return a `&str`: only a `fn` can. It can return a
    /// [copy](crate::copied).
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
    /// until the call is over. What it returns must be its own, such as a `String` and not a `&str`. It can borrow what
    /// [`offer`](Self::offer) lists, but it cannot take a type of the program: no [`Object`](crate::Object), and no `&T` or `&mut T` of one.
    ///
    /// A script always waits for it, so others can have their turn before it gets the result, even if that is there at once. The call goes on if the script
    /// closes the coroutine or resumes it by other means before that. The future is only dropped early if the script has to stop before its end, such as for a limit or for lack of memory.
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
                keep_navigator(l, navigator);
                push_require(l, navigator);
                // Last, because scripts would see it after an error. Without it they get no module, and so none of the
                // functions that use what `keep_navigator` has added.
                lua_setfield(l, LUA_GLOBALSINDEX, c"require".as_ptr());
            })
        }
    }

    /// Calls `report` with each error that nothing in a script catches, when it happens, unless it is the result of the script. In a VM that a script has made,
    /// there is nobody for that result, so `report` gets it too. Without this, they go to stderr. A panic in `report` ends the process.
    ///
    /// ```
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.report_failed_tasks(|error| println!("a task failed: {error}"));
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    pub fn report_failed_tasks(&mut self, report: impl Fn(String) + 'static) {
        // SAFETY: the tasks live as long as the VM, which is idle, so nothing else is using them.
        unsafe { (*self.tasks).report = Rc::new(report) };
    }

    /// Adds the lines of the stack to the text of each error that nothing in a script catches, as Lute does.
    ///
    /// ```
    /// let mut vm = luau_vm::Vm::new()?;
    /// vm.show_stack();
    /// let error = vm.run(c"=example", b"function buy() error('no pears') end buy()").unwrap_err();
    /// assert_eq!(error, "example:1: no pears\nstacktrace:\n[C] function error\nexample:1 function buy\nexample:1\n");
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    pub fn show_stack(&mut self) {
        // SAFETY: as above.
        unsafe { (*self.tasks).shows_stack = true };
    }

    /// Runs a script with globals and modules of its own, until neither it nor any of its tasks has something left to do.
    /// The VMs that it has created can go on after that: [`close`](Self::close) tells how to wait for them.
    ///
    /// An error that nothing catches ends its coroutine, and all others go on. As in Lute, it is the result only if the coroutine had its turn from the schedule, not from `task.spawn` or the like, and
    /// nothing at all was left to do then. Any other goes to what [`report_failed_tasks`](Self::report_failed_tasks) got, and does not count for the result.
    /// One in a VM that the script has created does not either.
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
    ///
    /// [`is_last_error_ignored`](Self::is_last_error_ignored) tells whether Lute would exit as if there was no error.
    pub fn run(&mut self, name: &CStr, source: &[u8]) -> Result<(), Error> {
        self.run_with_arguments(name, source, &[])
    }

    /// Like [`run`](Self::run), for a script that gets these texts as `...`. More than Luau has room for, which are about 8000, are an error.
    ///
    /// Native modules with [`NativeOffer::SCRIPT_ARGUMENTS`] get them too, and so do the VMs that the script creates.
    ///
    /// ```
    /// # let mut vm = luau_vm::Vm::new()?;
    /// vm.run_with_arguments(c"=example", b"assert(select(2, ...) == 'pears')", &[b"shop", b"pears"])?;
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    pub fn run_with_arguments(
        &mut self,
        name: &CStr,
        source: &[u8],
        arguments: &[&[u8]],
    ) -> Result<(), Error> {
        // SAFETY: the VM is open, and `&mut self` means it is idle.
        unsafe { (*self.tasks).is_last_error_ignored = false };
        if thread::panicking() {
            return Err("cannot run a script while the thread is panicking".into());
        }
        let script = Script {
            name,
            is_maybe_loaded: false,
            source,
            arguments,
            of_host: arguments,
        };
        // SAFETY: the VM is open, and `&mut self` means it is idle.
        unsafe { self.run_with_globals(&script, |_| ()) }
    }

    /// Compiles and loads a script as [`run`](Self::run) does, and runs nothing of it. So this finds all that keeps it from starting, also
    /// what only the compiler refuses, such as a call with too many arguments. The [limits](Self::limit) apply as for a script.
    ///
    /// ```
    /// # let mut vm = luau_vm::Vm::new()?;
    /// vm.check(c"=example", b"error('this does not run')")?;
    /// assert!(vm.check(c"=example", b"local = 1").is_err());
    /// # Ok::<(), luau_vm::Error>(())
    /// ```
    pub fn check(&mut self, name: &CStr, source: &[u8]) -> Result<(), Error> {
        if thread::panicking() {
            return Err("cannot check a script while the thread is panicking".into());
        }
        // SAFETY: the VM is open, and `&mut self` means it is idle. `protect` catches all errors of Luau, and
        // leaves nothing on the stack, so the function is garbage after it.
        unsafe {
            self.limiter.within(|| {
                self.limiter.start_script();
                let result = protect(self.main, |l| {
                    if !load_source(l, name, source) {
                        lua_error(l);
                    }
                });
                self.limiter.end_script();
                result
            })
        }
    }

    /// Gives every script that runs from now on what [`vm_functions`](crate::vm_functions) needs. `new_vm` makes the VM for each `create`, on a new
    /// thread. That has only what `new_vm` gives it, also `require`, which it needs.
    ///
    /// A script in a VM with [limits](Self::limit) gets an error from `create`: they would not count for what runs in the other VM.
    pub fn add_child_vms(
        &mut self,
        new_vm: impl Fn() -> Result<Self, Error> + Send + Sync + 'static,
    ) {
        // SAFETY: the tasks live as long as the VM, which is idle, so nothing else is using them.
        unsafe { (*self.tasks).new_child = Some(Arc::new(new_vm)) };
    }

    /// Closes this VM, as dropping it does, but does not wait for the VMs that its scripts have created. One of them can be waiting for something that the host has
    /// kept for a script, such as the end of a pipe. So let go of that before you drop the result, which waits.
    pub fn close(mut self) -> EndingVms {
        self.close_once()
    }

    fn close_once(&mut self) -> EndingVms {
        if self.main.is_null() {
            return EndingVms::default();
        }
        self.limiter.detach();
        // SAFETY: the VM is open, and nobody can use it after this. Then nobody can use the
        // navigator and the tasks either, which came from a `Box`.
        unsafe {
            lua_close(mem::replace(&mut self.main, ptr::null_mut()));
            if !self.navigator.is_null() {
                drop(Box::from_raw(self.navigator));
            }
            let mut tasks = Box::from_raw(self.tasks);
            mem::take(&mut tasks.children).into_ending()
        }
    }

    /// Runs what [`vm_functions`](crate::vm_functions) starts, until nothing can call it and nothing is left to do.
    /// An error that is the result has been reported too when this returns.
    pub(crate) fn run_as_child(
        &mut self,
        script: &CStr,
        is_maybe_loaded: bool,
        path: &[u8],
        of_host: &[&[u8]],
        parent: Parent,
    ) -> Result<(), Error> {
        // SAFETY: the VM is open and idle. The globals are set in a protected call.
        unsafe {
            (*self.tasks).parent = Some(Rc::new(parent));
            protect(self.main, |l| child::prepare(l))?;
            let script = Script {
                name: script,
                is_maybe_loaded,
                source: child::SOURCE,
                arguments: &[],
                of_host,
            };
            let result = self.run_with_globals(&script, |l| child::set_globals(l, path));
            result.map_err(|error| {
                let copy = try_copy_text(&error);
                abort_on_panic(|| ((*self.tasks).report)(error));
                copy.unwrap_or_else(|| NO_MEMORY.into())
            })
        }
    }

    /// Whether the error that [`run`](Self::run) has just returned changes nothing about how the script counts, which has not failed then. As in Lute, that is so if it comes right after a wait for a time.
    pub fn is_last_error_ignored(&self) -> bool {
        // SAFETY: the VM is open and idle, so nothing else uses this.
        unsafe { (*self.tasks).is_last_error_ignored }
    }

    /// # Safety
    /// The VM must be open and idle. `set_globals` must be sound for a state that runs a protected call, and gets the one of the script.
    unsafe fn run_with_globals(
        &self,
        script: &Script<'_>,
        set_globals: impl Fn(*mut lua_State),
    ) -> Result<(), Error> {
        /// So that nothing is left of them however the run ends.
        struct Forget(*mut Tasks);
        impl Drop for Forget {
            fn drop(&mut self) {
                // SAFETY: the VM is still open, and idle again.
                unsafe { (*self.0).script_arguments = &[] };
            }
        }

        // SAFETY: as above. The arguments outlive this call, and no Luau runs after it. `run_script` has Luau catch all errors.
        unsafe {
            #[expect(clippy::unnecessary_cast, reason = "it changes the lifetime")]
            let of_host = ptr::from_ref(script.of_host) as *const [&'static [u8]];
            (*self.tasks).script_arguments = of_host;
            let _forget = Forget(self.tasks);
            self.limiter.within(|| self.run_script(script, set_globals))
        }
    }

    /// # Safety
    /// As for [`run_with_globals`](Self::run_with_globals). Call this from within [`Limiter::within`].
    unsafe fn run_script(
        &self,
        script: &Script<'_>,
        set_globals: impl Fn(*mut lua_State),
    ) -> Result<(), Error> {
        let mut coroutine = ptr::null_mut();
        let mut reference = 0;
        // SAFETY: as above. `reference` keeps the script alive, which is new, until that ends. `protect` gets an idle state each time.
        unsafe {
            protect(self.main, |main| {
                // Modules are kept for the VM, and this script must not find what others did to them.
                self.forget_modules(main);
                // A script can replace the globals of the state it runs on, so none runs on `main`.
                coroutine = lua_newthread(main);
                reference = lua_ref(main, -1);
            })?;
            self.limiter.start_script();
            let loaded = load_script(self.main, coroutine, script, &self.limiter, set_globals)
                .and_then(|()| push_arguments(self.main, coroutine, script.arguments));
            let result = match loaded {
                Ok(count) => tasks::run(self.main, coroutine, reference, count),
                Err(error) => {
                    lua_unref(self.main, reference);
                    Err(error)
                }
            };
            self.limiter.end_script();
            if self.limiter.was_stopped() {
                (*self.tasks).is_last_error_ignored = false;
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
        drop(self.close_once());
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

struct Script<'a> {
    name: &'a CStr,
    /// Whether a script can have chosen the name, for source that it has loaded in the VM that created this one.
    is_maybe_loaded: bool,
    source: &'a [u8],
    /// What it gets as `...`.
    arguments: &'a [&'a [u8]],
    /// What the host gave the script, for native modules. In a VM of `vm.create`, it gave them to the first one.
    of_host: &'a [&'a [u8]],
}

/// Leaves the script on top of its coroutine as a function.
///
/// # Safety
/// `main` must be the idle main state of the VM, and `coroutine` a new one. `set_globals` must be sound for that while it runs a protected call.
unsafe fn load_script(
    main: *mut lua_State,
    coroutine: *mut lua_State,
    script: &Script<'_>,
    limiter: &Limiter,
    set_globals: impl Fn(*mut lua_State),
) -> Result<(), Error> {
    // SAFETY: as above, and each has room for the few values pushed here. The function is on `main` for a moment, because a
    // protected call leaves nothing on its own state.
    unsafe {
        protect(coroutine, |l| {
            luaL_sandboxthread(l);
            set_globals(l);
            let is_loaded = load_source(l, script.name, script.source);
            limiter.stop_if_too_late(l);
            if !is_loaded {
                lua_error(l);
            }
            if script.is_maybe_loaded {
                loaded::remember(l);
            }
            lua_xmove(l, main, 1);
        })?;
        lua_xmove(main, coroutine, 1);
    }
    Ok(())
}

/// Puts the arguments behind the script on its coroutine, and returns how many there are.
///
/// # Safety
/// As for [`load_script`], which must have loaded the script.
unsafe fn push_arguments(
    main: *mut lua_State,
    coroutine: *mut lua_State,
    arguments: &[&[u8]],
) -> Result<c_int, Error> {
    // As in Lute.
    let too_many = || Error::from("Failed to pass arguments to Luau");
    let count = c_int::try_from(arguments.len()).map_err(|_| too_many())?;
    let mut has_room = true;
    // SAFETY: as above. The coroutine is idle and has room. Each text is made on `main`, where Luau catches the error if there is not enough memory.
    unsafe {
        protect(main, |main| {
            has_room = lua_checkstack(coroutine, count) != 0;
            if has_room {
                for argument in arguments {
                    lua_pushlstring(main, argument.as_ptr().cast(), argument.len());
                    lua_xmove(main, coroutine, 1);
                }
            }
        })?;
    }
    has_room.then_some(count).ok_or_else(too_many)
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
        // As in Lute. So a function can be put where it is called, and is not in the lines of an error then.
        let mut options = lua_CompileOptions {
            optimization_level: 2,
            debug_level: 2,
            type_info_level: 1,
            coverage_level: 0,
            others: [ptr::null(); 10],
        };
        // SAFETY: the pointers are valid.
        let data = unsafe {
            luau_compile(
                source.as_ptr().cast(),
                source.len(),
                &mut options,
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
