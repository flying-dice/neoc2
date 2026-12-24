use std::{
    ffi::{CStr, c_char, c_int},
    ptr, thread,
};

use crate::sys::*;

use crate::{
    integer::add_types,
    state::{Returned, State, abort_on_panic, c_function, set_function, text_at},
    typed::Function,
};

/// One Luau VM, for one thread.
pub struct Vm(*mut lua_State);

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
        let vm = Self(l);
        // SAFETY: the VM is open and idle, and `l` is running a protected call.
        unsafe {
            protect(l, |l| {
                luaL_openlibs(l);
                #[cfg(feature = "luajit")]
                load_prelude(l);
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
    /// It takes up to 8 arguments: `f64`, `&str`, and whole numbers of up to 64 bits. It returns
    /// nothing, `f64`, `String`, a `&str` from its arguments, such a whole number, or a `Result` of
    /// one of these with an error that implements [`ErrorCode`](crate::ErrorCode). A script that
    /// passes something else gets an error, as it does for an `Err`, and for a panic. When Rust
    /// itself runs out of memory, the process ends.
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
    pub fn offer<F, Arguments, R>(&mut self, name: &CStr, function: F) -> Result<(), Error>
    where
        F: for<'call> Function<'call, Arguments, R> + 'static,
    {
        if <F as Function<'static, Arguments, R>>::NEEDS_INTEGER_TYPES {
            // SAFETY: the VM is open, and `&mut self` means it is idle. `l` is running a protected
            // call, on a stack with nothing else on it.
            unsafe { protect(self.0, |l| add_types(l))? };
        }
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
        // SAFETY: `c_function` makes one that is sound to call from any script.
        unsafe { self.add_global(name, c_function(function)) }
    }

    /// Sets a global function that keeps its name as its first upvalue.
    ///
    /// Apart from `register`, so that the program has it once and not for every function.
    ///
    /// # Safety
    /// `function` must be sound to call from any script.
    unsafe fn add_global(&mut self, name: &CStr, function: lua_CFunction) -> Result<(), Error> {
        // SAFETY: the VM is open, and `&mut self` means it is idle. `l` is running a protected call.
        unsafe {
            let result = protect(self.0, |l| {
                lua_setreadonly(l, LUA_GLOBALSINDEX, 0);
                set_function(l, LUA_GLOBALSINDEX, name, function);
            });
            // Setting the flag never raises, while clearing it can.
            lua_setreadonly(self.0, LUA_GLOBALSINDEX, 1);
            result
        }
    }

    /// Runs a script with globals of its own.
    ///
    /// Luau shows a `name` that starts with `=` or `@` as it is, without that sign.
    ///
    /// Give the thread 2 MB of stack, as Rust gives a new one. Source as deeply nested as Luau
    /// allows takes 1.7 MB on Windows and 1.2 MB on Linux, and an overflow ends the process.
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
            protect(self.0, |main| {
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
        // SAFETY: the VM is open, and nobody can use it after this.
        unsafe { lua_close(self.0) };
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
        #[cfg(feature = "luajit")]
        let converted;
        #[cfg(feature = "luajit")]
        let source = if is_plain_lua(l, source) {
            source
        } else {
            converted = crate::convert::to_luajit(source);
            &converted
        };
        let bytecode = Bytecode::compile(source);
        // Leaves the script on top, or what is wrong with it.
        let loaded = luau_load(l, name.as_ptr(), bytecode.data, bytecode.size, 0) == LUA_OK;
        if !loaded || lua_pcall(l, 0, 0, 0) != LUA_OK {
            luaL_tolstring(l, -1, ptr::null_mut());
            lua_error(l);
        }
    }
}

/// Whether LuaJIT runs the source as it is, which saves the slow conversion.
///
/// # Safety
/// As for `run_or_raise`.
#[cfg(feature = "luajit")]
unsafe fn is_plain_lua(l: *mut lua_State, source: &[u8]) -> bool {
    if crate::convert::may_loop_over_table(source) {
        return false;
    }
    // SAFETY: as above. What is loaded, or the error, is taken off again.
    unsafe {
        let status = luau_load(l, c"=".as_ptr(), source.as_ptr().cast(), source.len(), 0);
        lua_settop(l, 0);
        status == LUA_OK
    }
}

/// # Safety
/// As for `run_or_raise`, in a VM that no script has run in.
#[cfg(feature = "luajit")]
unsafe fn load_prelude(l: *mut lua_State) {
    let source = crate::convert::PRELUDE;
    // SAFETY: as above.
    unsafe {
        let name = c"=prelude".as_ptr();
        let loaded = luau_load(l, name, source.as_ptr().cast(), source.len(), 0) == LUA_OK;
        if !loaded || lua_pcall(l, 0, 0, 0) != LUA_OK {
            lua_error(l);
        }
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
