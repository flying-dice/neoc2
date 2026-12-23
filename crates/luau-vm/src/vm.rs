use std::{
    ffi::{CStr, c_char, c_int},
    mem, ptr, slice, thread,
};

use luau_sys::*;

use crate::state::{Returned, State, abort_on_panic, call};

/// One Luau VM, for one thread.
pub struct Vm(*mut lua_State);

/// Why something could not be done in the VM.
pub type Error = String;

impl Vm {
    /// A VM with Luau's own libraries, which scripts cannot change.
    pub fn new() -> Result<Self, Error> {
        // SAFETY: needs nothing.
        let l = unsafe { luaL_newstate() };
        if l.is_null() {
            return Err("not enough memory".into());
        }
        let vm = Self(l);
        // SAFETY: the VM is open and idle, and `l` is running a protected call.
        unsafe {
            protect(l, |l| {
                luaL_openlibs(l);
                luaL_sandbox(l);
            })?;
        }
        Ok(vm)
    }

    /// Gives every script that runs from now on a global function.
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
        const {
            assert!(
                size_of::<F>() == 0,
                "a registered function cannot capture anything"
            )
        };
        mem::forget(function);

        // SAFETY: the VM is open, and `&mut self` means it is idle. `l` is running a protected call,
        // and `call` finds its `F` forgotten above. Luau copies the name.
        unsafe {
            let result = protect(self.0, |l| {
                lua_setreadonly(l, LUA_GLOBALSINDEX, 0);
                lua_pushcclosurek(l, Some(call::<F>), name.as_ptr(), 0, None);
                lua_setfield(l, LUA_GLOBALSINDEX, name.as_ptr());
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
            LUA_TSTRING => top_text(l),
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
        let bytecode = Bytecode::compile(source);
        // Leaves the script on top, or what is wrong with it.
        let loaded = luau_load(l, name.as_ptr(), bytecode.data, bytecode.size, 0) == LUA_OK;
        if !loaded || lua_pcall(l, 0, 0, 0) != LUA_OK {
            luaL_tolstring(l, -1, ptr::null_mut());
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

/// # Safety
/// There must be a string on top of the stack of `l`.
unsafe fn top_text(l: *mut lua_State) -> String {
    let mut size = 0;
    // SAFETY: it is a string, so this neither changes it nor returns null.
    let bytes = unsafe { slice::from_raw_parts(lua_tolstring(l, -1, &mut size).cast(), size) };
    String::from_utf8_lossy(bytes).into_owned()
}
