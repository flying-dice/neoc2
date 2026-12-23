use std::{
    ffi::c_int, marker::PhantomData, mem, process, ptr::NonNull, slice, sync::mpsc, thread,
    time::Duration,
};

use luau_sys::*;

/// One call from a script to a Rust function.
///
/// Arguments count from 1, as in Luau's messages, and only 1 to 20 can be read: any other index
/// panics, which ends the process. When a script passes the wrong argument, reading it raises an
/// error in the script. That unwinds through the Rust function, so destructors run, but
/// `catch_unwind` cannot catch it and ends the process. So does an error that a destructor raises
/// meanwhile: do not use a `State` in one.
///
/// A text is only there during the call, and returning uses the `State` up:
///
/// ```compile_fail
/// # let mut vm = luau_vm::Vm::new().unwrap();
/// # static KEPT: std::sync::Mutex<&[u8]> = std::sync::Mutex::new(b"");
/// vm.register(c"keep", |state| {
///     *KEPT.lock().unwrap() = state.text(1);
///     state.return_number(0.0)
/// });
/// ```
///
/// ```compile_fail
/// # let mut vm = luau_vm::Vm::new().unwrap();
/// vm.register(c"twice", |state| {
///     state.return_number(1.0);
///     state.return_number(2.0)
/// });
/// ```
pub struct State<'call>(*mut lua_State, PhantomData<&'call ()>);

/// What a Rust function gives back to the script. Only [`State`] makes one, and is used up by it,
/// so a function cannot claim results that are not there, or run out of room for them.
pub struct Returned<'call>(c_int, PhantomData<&'call ()>);

impl<'call> State<'call> {
    #[inline]
    pub fn number(&self, argument: c_int) -> f64 {
        check_index(argument);
        // SAFETY: the call is running, and the index is one Luau allows.
        unsafe { luaL_checknumber(self.0, argument) }
    }

    /// The bytes of a text, which need not be UTF-8.
    #[inline]
    pub fn text(&self, argument: c_int) -> &'call [u8] {
        check_index(argument);
        let mut size = 0;
        // SAFETY: as in `number`. Nothing here removes an argument, so Luau keeps the text, which
        // never moves or changes, until the call ends.
        unsafe {
            let text = luaL_checklstring(self.0, argument, &mut size);
            slice::from_raw_parts(text.cast(), size)
        }
    }

    #[inline]
    pub fn return_number(self, number: f64) -> Returned<'call> {
        // SAFETY: the call is running, and has room for this one value.
        unsafe { lua_pushnumber(self.0, number) };
        Returned(1, PhantomData)
    }

    #[inline]
    pub(crate) fn return_text(self, text: &str) -> Returned<'call> {
        // SAFETY: as in `return_number`. Luau copies the text.
        unsafe { lua_pushlstring(self.0, text.as_ptr().cast(), text.len()) };
        Returned(1, PhantomData)
    }

    #[inline]
    pub(crate) fn return_nothing(self) -> Returned<'call> {
        Returned(0, PhantomData)
    }

    /// Raises an error in the script, at the line of the call.
    pub fn raise(&self, message: &str) -> ! {
        // SAFETY: the call is running, and has room for these two values.
        unsafe { raise(self.0, message) }
    }

    /// Raises an error that says which argument is wrong, in the words of Luau's own.
    pub(crate) fn refuse(&self, argument: c_int, expected: &str) -> ! {
        let name = self.function_name();
        self.raise(&format!(
            "invalid argument #{argument} to '{name}' ({expected})"
        ))
    }

    /// Raises a table with the code and the message, which shows as the message at the line of the
    /// call.
    pub(crate) fn raise_with_code(&self, code: &str, message: &str) -> ! {
        /// The `__tostring` of the error. Its text is its first upvalue.
        unsafe extern "C-unwind" fn show(l: *mut lua_State) -> c_int {
            // SAFETY: the call is running, and has room for this one value.
            unsafe { lua_pushvalue(l, FIRST_UPVALUE) };
            1
        }

        let l = self.0;
        // SAFETY: the call is running, and has room for the few values pushed here. Each index is
        // of a table made here.
        unsafe {
            lua_createtable(l, 0, 2);
            lua_pushlstring(l, code.as_ptr().cast(), code.len());
            lua_setfield(l, -2, c"code".as_ptr());
            lua_pushlstring(l, message.as_ptr().cast(), message.len());
            lua_setfield(l, -2, c"message".as_ptr());

            // Each error has its own metatable, so there is none that scripts could change for all.
            lua_createtable(l, 0, 1);
            push_with_place(l, message);
            lua_pushcclosurek(l, Some(show), c"__tostring".as_ptr(), 1, None);
            lua_setfield(l, -2, c"__tostring".as_ptr());
            lua_setmetatable(l, -2);
            lua_error(l)
        }
    }

    /// The name that this function was registered with.
    pub(crate) fn function_name(&self) -> String {
        // SAFETY: the call is running, and `Vm::register` gave its function this upvalue, a text.
        unsafe { text_at(self.0, FIRST_UPVALUE) }
    }
}

/// Raises an error at the line of the script that made the running call.
///
/// # Safety
/// `l` must be running a call, with room for two values.
pub(crate) unsafe fn raise(l: *mut lua_State, message: &str) -> ! {
    // SAFETY: as above.
    unsafe {
        push_with_place(l, message);
        lua_error(l)
    }
}

/// Pushes a message after the line of the script that made the running call.
///
/// # Safety
/// `l` must be running a call, with room for two values.
unsafe fn push_with_place(l: *mut lua_State, message: &str) {
    // SAFETY: as above. Luau copies the message.
    unsafe {
        luaL_where(l, 1);
        lua_pushlstring(l, message.as_ptr().cast(), message.len());
        lua_concat(l, 2);
    }
}

/// # Safety
/// There must be a string at this index of `l`.
pub(crate) unsafe fn text_at(l: *mut lua_State, index: c_int) -> String {
    let mut size = 0;
    // SAFETY: it is a string, so this neither changes it nor returns null.
    let bytes = unsafe { slice::from_raw_parts(lua_tolstring(l, index, &mut size).cast(), size) };
    String::from_utf8_lossy(bytes).into_owned()
}

/// Luau reads whatever is in memory for an index outside these. Costs nothing for a constant.
#[inline]
fn check_index(argument: c_int) {
    assert!(
        (1..=LUA_MINSTACK).contains(&argument),
        "no argument {argument}"
    );
}

/// What Luau calls for a registered `F`.
///
/// # Safety
/// `F` must have no size, and a value of it must have been forgotten.
pub(crate) unsafe extern "C-unwind" fn call<F>(l: *mut lua_State) -> c_int
where
    F: for<'call> Fn(State<'call>) -> Returned<'call>,
{
    // SAFETY: the forgotten value has no size, so it is at every aligned address.
    let function = unsafe { NonNull::<F>::dangling().as_ref() };
    abort_on_panic(|| function(State(l, PhantomData)).0)
}

/// Runs Rust that Luau called. A Luau error may unwind from it into Luau, but a panic must not.
#[inline]
pub(crate) fn abort_on_panic<R>(rust: impl FnOnce() -> R) -> R {
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            if thread::panicking() {
                flush_and_abort();
            }
        }
    }

    let guard = Guard;
    let result = rust();
    mem::forget(guard);
    result
}

/// Writes out what C still holds of what scripts have printed.
///
/// Needed before `std::process::exit`, which on Windows ends the process without that.
pub fn flush_output() {
    // SAFETY: needs nothing.
    unsafe { flush_stdout() };
}

/// Ends the process, and gives what scripts have printed 5 seconds to get out.
#[cold]
fn flush_and_abort() -> ! {
    let (sender, flushed) = mpsc::channel();
    // On its own thread, because this never ends while another thread is stuck in `stdout`, or
    // nobody reads what is written to it.
    let _ = thread::Builder::new().spawn(move || {
        flush_output();
        sender.send(())
    });
    let _ = flushed.recv_timeout(Duration::from_secs(5));
    process::abort()
}
