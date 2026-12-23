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
/// `catch_unwind` cannot catch it and ends the process.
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

    /// Raises an error in the script, at the line of the call.
    pub fn raise(&self, message: &str) -> ! {
        // SAFETY: the call is running, and has room for these two values.
        unsafe {
            luaL_where(self.0, 1);
            lua_pushlstring(self.0, message.as_ptr().cast(), message.len());
            lua_concat(self.0, 2);
            lua_error(self.0)
        }
    }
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

/// Ends the process, and gives what scripts have printed 5 seconds to get out.
#[cold]
fn flush_and_abort() -> ! {
    let (sender, flushed) = mpsc::channel();
    // On its own thread, because this never ends while another thread is stuck in `stdout`, or
    // nobody reads what is written to it.
    let _ = thread::Builder::new().spawn(move || {
        // SAFETY: needs nothing.
        unsafe { flush_stdout() };
        sender.send(())
    });
    let _ = flushed.recv_timeout(Duration::from_secs(5));
    process::abort()
}
