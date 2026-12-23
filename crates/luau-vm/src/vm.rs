use std::{
    ffi::{CStr, c_char, c_int},
    marker::PhantomData,
    mem, ptr, thread,
};

use luau_sys::*;

use crate::{
    require::{Files, Module, Navigator, push_require},
    state::{Returned, State, abort_on_panic, call, text_at},
    typed::Function,
};

/// One Luau VM, for one thread.
pub struct Vm {
    main: *mut lua_State,
    /// From a `Box`, or null. `require` uses it for as long as the VM is open.
    navigator: *mut Navigator,
}

/// Why something could not be done in the VM.
pub type Error = String;

impl Vm {
    /// A VM with Luau's own libraries, which scripts cannot change.
    pub fn new() -> Result<Self, Error> {
        // SAFETY: needs nothing, and nobody else has the new state.
        unsafe { Self::open(luaL_newstate()) }
    }

    /// # Safety
    /// `l` must be null or a new main state, which this VM then owns.
    pub(crate) unsafe fn open(l: *mut lua_State) -> Result<Self, Error> {
        if l.is_null() {
            return Err("not enough memory".into());
        }
        let vm = Self {
            main: l,
            navigator: ptr::null_mut(),
        };
        // SAFETY: the VM is open and idle, and `l` is running a protected call.
        unsafe {
            protect(l, |l| {
                luaL_openlibs(l);
                luaL_sandbox(l);
            })?;
        }
        Ok(vm)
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
    /// It takes up to 8 arguments: `f64`, `&str`, and whole numbers of up to 32 bits. It returns
    /// nothing, `f64`, `String`, a `&str` from its arguments, such a whole number, or a `Result` of
    /// one of these with an error that implements [`ErrorCode`](crate::ErrorCode). A script that
    /// passes something else gets an error, as it does for an `Err`, and for a panic. When Rust
    /// itself runs out of memory, the process ends.
    ///
    /// A closure must name the types of its arguments, and cannot return a `&str`: only a `fn` can.
    ///
    /// Whole numbers of 64 bits would lose digits, so they do not compile:
    ///
    /// ```compile_fail,E0277
    /// # let mut vm = luau_vm::Vm::new().unwrap();
    /// vm.offer(c"largest", || u64::MAX);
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
    /// The name and what it can capture are as in [`register`](Self::register).
    pub fn offer<F, Arguments, R>(&mut self, name: &CStr, function: F) -> Result<(), Error>
    where
        F: for<'call> Function<'call, Arguments, R> + 'static,
    {
        self.register(name, move |state| function.call(state))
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
        self.add_function(name, entry(function))
    }

    /// Not part of `register`, so that the program has it once and not for every function.
    fn add_function(&mut self, name: &CStr, function: Entry) -> Result<(), Error> {
        // SAFETY: `l` is running a protected call, and has room for this one value.
        unsafe { self.add_global(name, |l| push_function(l, name, function)) }
    }

    /// # Safety
    /// `push` must leave one value on the stack of the state it gets, which runs a protected call.
    unsafe fn add_global(
        &mut self,
        name: &CStr,
        push: impl Fn(*mut lua_State),
    ) -> Result<(), Error> {
        // SAFETY: the VM is open, and `&mut self` means it is idle. `l` is running a protected call.
        // Luau copies the name.
        unsafe {
            let result = protect(self.main, |l| {
                lua_setreadonly(l, LUA_GLOBALSINDEX, 0);
                push(l);
                lua_setfield(l, LUA_GLOBALSINDEX, name.as_ptr());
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
    /// Returns an error if the VM has it already. After any error, such as too little memory, the VM
    /// cannot get it any more.
    pub fn add_require(
        &mut self,
        files: impl Files + 'static,
        modules: &'static [Module],
    ) -> Result<(), Error> {
        if !self.navigator.is_null() {
            return Err("the VM has `require` already".into());
        }
        self.navigator = Box::into_raw(Box::new(Navigator::new(Box::new(files), modules)));
        let navigator = self.navigator;
        // SAFETY: `l` is running a protected call. The navigator is dropped after the VM is closed.
        unsafe { self.add_global(c"require", |l| push_require(l, navigator)) }
    }

    /// Runs a script with globals of its own.
    ///
    /// Luau shows a `name` that starts with `=` or `@` as it is, without that sign.
    ///
    /// Give the thread 2 MB of stack, as Rust gives a new one. Source as deeply nested as Luau
    /// allows takes 1.7 MB on Windows and 1.2 MB on Linux, and an overflow ends the process.
    /// Modules that load each other take up to 0.4 MB more.
    ///
    /// Returns an error if the thread is panicking.
    pub fn run(&mut self, name: &CStr, source: &[u8]) -> Result<(), Error> {
        if thread::panicking() {
            return Err("cannot run a script while the thread is panicking".into());
        }
        let mut result = Ok(());
        // SAFETY: the VM is open, and `&mut self` means it is idle. The stack of `main` keeps
        // `script` alive, which is new, and runs `run_or_raise` in a protected call.
        unsafe {
            protect(self.main, |main| {
                // A script can replace the globals of the state it runs on, so none runs on `main`.
                let script = lua_newthread(main);
                result = protect(script, |script| run_or_raise(script, name, source));
            })?;
        }
        result
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        // SAFETY: the VM is open, and nobody can use it after this. Then nobody can use the
        // navigator either, which came from a `Box`.
        unsafe {
            lua_close(self.main);
            if !self.navigator.is_null() {
                drop(Box::from_raw(self.navigator));
            }
        }
    }
}

/// A Rust function with the name that scripts know it by, for a [`Module`].
pub struct Offer {
    pub(crate) name: &'static CStr,
    pub(crate) function: Entry,
    /// What the function captured may be for this thread only.
    this_thread: PhantomData<*const ()>,
}

impl Offer {
    /// Takes the functions that [`Vm::offer`] takes.
    pub fn new<F, Arguments, R>(name: &'static CStr, function: F) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + 'static,
    {
        Self {
            name,
            function: entry(move |state: State<'_>| function.call(state)),
            this_thread: PhantomData,
        }
    }
}

/// What Luau calls for a Rust function, which only [`entry`] makes. Any script may call it.
#[derive(Clone, Copy)]
pub(crate) struct Entry(lua_CFunction);

fn entry<F>(function: F) -> Entry
where
    F: for<'call> Fn(State<'call>) -> Returned<'call> + 'static,
{
    const {
        assert!(
            size_of::<F>() == 0,
            "a registered function cannot capture anything"
        );
        assert!(
            !mem::needs_drop::<F>(),
            "what a registered function captures would never be dropped"
        );
    };
    // `call` needs an `F` that was forgotten.
    mem::forget(function);
    Entry(call::<F>)
}

/// # Safety
/// `l` must be running a protected call, with room for two values.
pub(crate) unsafe fn push_function(l: *mut lua_State, name: &CStr, Entry(function): Entry) {
    // SAFETY: as above. Luau copies the name, which is also the upvalue that
    // `State::function_name` reads.
    unsafe {
        lua_pushstring(l, name.as_ptr());
        lua_pushcclosurek(l, Some(function), name.as_ptr(), 1, None);
    }
}

/// Runs `body` in a call where Luau catches the errors of `l`, so that none can escape.
///
/// # Safety
/// `l` must be alive, and not running anything.
unsafe fn protect<F: FnMut(*mut lua_State)>(l: *mut lua_State, mut body: F) -> Result<(), Error> {
    unsafe extern "C-unwind" fn run_body<F: FnMut(*mut lua_State)>(l: *mut lua_State) -> c_int {
        // SAFETY: this is the `body` below, which is not used until this call ends.
        let body = unsafe { &mut *lua_touserdata(l, 1).cast::<F>() };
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

/// Raises what goes wrong as a text, which a script's own `__tostring` may make.
///
/// # Safety
/// `l` must be a new script state that is running a protected call.
unsafe fn run_or_raise(l: *mut lua_State, name: &CStr, source: &[u8]) {
    // SAFETY: `l` is running a protected call, and has room for the few values pushed here.
    unsafe {
        luaL_sandboxthread(l);
        if !load_source(l, name, source) || lua_pcall(l, 0, 0, 0) != LUA_OK {
            luaL_tolstring(l, -1, ptr::null_mut());
            lua_error(l);
        }
    }
}

/// Leaves the script on top as a function, or returns `false` and leaves what is wrong with it.
///
/// # Safety
/// `l` must have room for one value, and must be in a protected call.
pub(crate) unsafe fn load_source(l: *mut lua_State, name: &CStr, source: &[u8]) -> bool {
    // SAFETY: as above.
    unsafe {
        let bytecode = Bytecode::compile(source);
        luau_load(l, name.as_ptr(), bytecode.data, bytecode.size, 0) == LUA_OK
    }
}

struct Bytecode {
    data: *mut c_char,
    size: usize,
}

impl Bytecode {
    /// A mistake in the source is found by `luau_load`, in the bytecode.
    ///
    /// # Safety
    /// Must be in a protected call: the compiler throws when it is out of memory.
    unsafe fn compile(source: &[u8]) -> Self {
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
        assert!(!data.is_null(), "not enough memory");
        Self { data, size }
    }
}

impl Drop for Bytecode {
    fn drop(&mut self) {
        // SAFETY: `luau_compile` allocated it for us.
        unsafe { free(self.data.cast()) };
    }
}
