use std::{
    cell::RefCell,
    ffi::{CStr, c_int},
    io::{self, StderrLock, StdoutLock},
    marker::PhantomData,
    mem, process,
    ptr::{self, NonNull},
    slice,
    sync::mpsc,
    thread,
    time::Duration,
};

use luau_sys::*;

use crate::{
    copied::{Copied, Failure},
    integer::{Integer, Kind},
    memory,
    object::{self, Content, Stored},
    run_end::raise_if_over,
    schedule::{Call, Finish},
    tasks::{finish_wait_for_call, wait_for_call},
};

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
pub struct State<'call>(pub(crate) *mut lua_State, PhantomData<&'call ()>);

/// What a Rust function gives back to the script. Only [`State`] makes one, and is used up by it,
/// so a function cannot claim results that are not there, or run out of room for them.
pub struct Returned<'call>(c_int, PhantomData<&'call ()>);

impl<'call> State<'call> {
    /// # Safety
    /// As for [`end_time`](crate::limits::end_time).
    #[cfg(test)]
    pub(crate) unsafe fn end_time(&self) {
        // SAFETY: as above, and the call is running.
        unsafe { crate::limits::end_time(self.0) }
    }

    #[inline]
    pub fn number(&self, argument: c_int) -> f64 {
        check_index(argument);
        // SAFETY: the call is running, and the index is one Luau allows.
        unsafe { luaL_checknumber(self.0, argument) }
    }

    #[inline]
    pub(crate) fn boolean(&self, argument: c_int) -> bool {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { luaL_checkboolean(self.0, argument) != 0 }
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

    /// Nothing if it is something else. Unlike `number`, it does not take a text for a number.
    #[inline]
    pub(crate) fn number_only(&self, argument: c_int) -> Option<f64> {
        self.is_number(argument).then(|| self.number(argument))
    }

    #[inline]
    pub(crate) fn argument_count(&self) -> c_int {
        // SAFETY: the call is running, and has nothing but its arguments on the stack yet.
        unsafe { lua_gettop(self.0) }
    }

    #[inline]
    pub(crate) fn is_number(&self, argument: c_int) -> bool {
        self.luau_type(argument) == LUA_TNUMBER
    }

    #[inline]
    pub(crate) fn is_boolean(&self, argument: c_int) -> bool {
        self.luau_type(argument) == LUA_TBOOLEAN
    }

    #[inline]
    pub(crate) fn is_text(&self, argument: c_int) -> bool {
        self.luau_type(argument) == LUA_TSTRING
    }

    #[inline]
    fn luau_type(&self, argument: c_int) -> c_int {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { lua_type(self.0, argument) }
    }

    /// Nothing if it is something else.
    pub(crate) fn integer(&self, argument: c_int) -> Option<Integer> {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { any_integer_at(self.0, argument) }
    }

    /// Nothing if it is something else, an integer of the other kind too.
    #[inline]
    pub(crate) fn integer_of(&self, kind: Kind, argument: c_int) -> Option<Integer> {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { integer_at(self.0, kind, argument) }
    }

    /// Nothing if it is something else, an object of another type too.
    #[inline]
    pub(crate) fn object<T: 'static>(&self, argument: c_int) -> Option<&'call RefCell<Content<T>>> {
        check_index(argument);
        // SAFETY: as in `number`. Nothing here removes an argument, so it is there until the call ends.
        unsafe { object::content(self.0, argument) }
    }

    /// Nothing if it is no object.
    pub(crate) fn stored(&self, argument: c_int) -> Option<&'call Stored> {
        check_index(argument);
        // SAFETY: as in `object`.
        unsafe { object::stored(self.0, argument) }
    }

    /// Raises an error if it is missing. `nil` is there.
    pub(crate) fn check_any(&self, argument: c_int) {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { luaL_checkany(self.0, argument) }
    }

    #[inline]
    pub(crate) fn collect_if_due(&self) {
        // SAFETY: the call is running, and Luau has room for a few values in each.
        unsafe { memory::collect_if_due(self.0) };
    }

    /// The type of an argument as `typeof` gives it, or "no value" if it is missing.
    pub(crate) fn type_name(&self, argument: c_int) -> String {
        check_index(argument);
        // SAFETY: as in `number`. The name is a text that ends in 0, and is copied at once.
        let name = unsafe { CStr::from_ptr(luaL_typename(self.0, argument)) };
        name.to_string_lossy().into_owned()
    }

    #[inline]
    pub fn return_number(self, number: f64) -> Returned<'call> {
        // SAFETY: the call is running, and has room for this one value.
        unsafe { lua_pushnumber(self.0, number) };
        Returned(1, PhantomData)
    }

    /// The VM must know the types: see `integer::add_types`.
    #[inline]
    pub(crate) fn return_integer(self, integer: Integer) -> Returned<'call> {
        // SAFETY: as in `return_number`.
        unsafe { push_integer(self.0, integer) };
        Returned(1, PhantomData)
    }

    #[inline]
    pub(crate) fn return_boolean(self, boolean: bool) -> Returned<'call> {
        // SAFETY: as in `return_number`.
        unsafe { lua_pushboolean(self.0, boolean.into()) };
        Returned(1, PhantomData)
    }

    /// The texts of the first two arguments as one. Raises an error, as Luau does, if one is not a
    /// text, a number or an [`Integer`].
    pub(crate) fn return_joined(self) -> Returned<'call> {
        for argument in [1, 2] {
            // SAFETY: as in `number`.
            let luau_type = unsafe { lua_type(self.0, argument) };
            if ![LUA_TSTRING, LUA_TNUMBER].contains(&luau_type) && self.integer(argument).is_none()
            {
                let (a, b) = (self.type_name(1), self.type_name(2));
                self.raise(&format!("attempt to concatenate {a} with {b}"))
            }
        }
        // SAFETY: the call is running, and has room for these two values. Both arguments are there.
        unsafe {
            luaL_tolstring(self.0, 1, ptr::null_mut());
            luaL_tolstring(self.0, 2, ptr::null_mut());
            lua_concat(self.0, 2);
        }
        Returned(1, PhantomData)
    }

    #[inline]
    pub(crate) fn return_text(self, text: &[u8]) -> Returned<'call> {
        // SAFETY: as in `return_number`.
        unsafe { push_text(self.0, text) };
        Returned(1, PhantomData)
    }

    /// A table with these texts, in this order.
    pub(crate) fn return_texts(self, texts: &[impl AsRef<[u8]>]) -> Returned<'call> {
        let Ok(count) = c_int::try_from(texts.len()) else {
            self.raise(&format!("{} texts are too many for a table", texts.len()))
        };
        // SAFETY: the call is running, and has room for these two values. The table is below the text on the
        // stack.
        unsafe {
            lua_createtable(self.0, count, 0);
            for (place, text) in (1..).zip(texts) {
                push_text(self.0, text.as_ref());
                lua_rawseti(self.0, -2, place);
            }
        }
        Returned(1, PhantomData)
    }

    pub(crate) fn return_object<T: 'static>(self, value: T) -> Returned<'call> {
        // SAFETY: the call is running, and has room for a few values. A `Vm` prepares its state for objects.
        unsafe { object::push(self.0, value) };
        Returned(1, PhantomData)
    }

    #[inline]
    pub(crate) fn return_nothing(self) -> Returned<'call> {
        Returned(0, PhantomData)
    }

    /// `nil`, for a value that is not there.
    #[inline]
    pub(crate) fn return_nil(self) -> Returned<'call> {
        // SAFETY: as in `return_number`.
        unsafe { lua_pushnil(self.0) };
        Returned(1, PhantomData)
    }

    /// The results of both, one after the other.
    #[inline]
    pub(crate) fn return_both(
        self,
        one: impl FnOnce(Self) -> Returned<'call>,
        other: impl FnOnce(Self) -> Returned<'call>,
    ) -> Returned<'call> {
        let count = one(Self(self.0, PhantomData)).0;
        // Both can be pairs themselves, so there is no end to what `one` can leave on the stack.
        // SAFETY: the call is running.
        unsafe { luaL_checkstack(self.0, LUA_MINSTACK, c"results".as_ptr()) };
        Returned(count + other(self).0, PhantomData)
    }

    /// Lets `call` borrow from what is held for the time of the call.
    #[inline]
    pub(crate) fn call_with<Held>(
        self,
        mut held: Held,
        call: impl for<'short> FnOnce(&'short mut Held, State<'short>) -> Returned<'short>,
    ) -> Returned<'call> {
        let count = call(&mut held, State(self.0, PhantomData)).0;
        Returned(count, PhantomData)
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

    /// Raises an error that says which type an argument should have, in Luau's own words.
    pub(crate) fn refuse_type(&self, argument: c_int, expected: &CStr) -> ! {
        check_index(argument);
        // SAFETY: the call is running, and the index is one Luau allows. Luau copies the text.
        unsafe { luaL_typeerrorL(self.0, argument, expected.as_ptr()) }
    }

    /// Raises a table with the code and the message, which shows as the message at the line of the
    /// call.
    pub(crate) fn raise_with_code(&self, code: &str, message: &str) -> ! {
        let l = self.0;
        // SAFETY: the call is running, and has room for the few values pushed here. Each index is
        // of a table made here.
        unsafe {
            lua_createtable(l, 0, 2);
            push_text(l, code.as_bytes());
            lua_setfield(l, -2, c"code".as_ptr());
            push_text(l, message.as_bytes());
            lua_setfield(l, -2, c"message".as_ptr());

            push_with_place(l, message);
            raise_table(l)
        }
    }

    /// Returns what came from another VM.
    pub(crate) fn return_copied(self, values: &Copied) -> Returned<'call> {
        // SAFETY: the call is running, and this pushes so many.
        unsafe {
            let count = values.push(self.0);
            self.return_pushed(count)
        }
    }

    /// # Safety
    /// So many values must be on top of the stack for the script.
    pub(crate) unsafe fn return_pushed(self, count: c_int) -> Returned<'call> {
        Returned(count, PhantomData)
    }

    /// Raises an error that came from another VM, which has its place already, or none.
    pub(crate) fn raise_failure(&self, failure: &Failure) -> ! {
        let l = self.0;
        // SAFETY: the call is running, and has room for these values.
        unsafe {
            match failure {
                Failure::Shown {
                    table: Some(table),
                    text,
                } => {
                    table.push_one(l);
                    text.push_one(l);
                    assert_eq!(lua_type(l, -2), LUA_TTABLE);
                    raise_table(l)
                }
                _ => {
                    push_failure_value(l, failure);
                    lua_error(l)
                }
            }
        }
    }

    /// The name that this function was registered with.
    pub(crate) fn function_name(&self) -> String {
        // SAFETY: the call is running, and `set_function` gave its function this upvalue, a text.
        unsafe { text_at(self.0, FIRST_UPVALUE) }
    }
}

/// The `__tostring` of an error from [`raise_table`]. Its text is its first upvalue.
unsafe extern "C-unwind" fn show_text_of_error(l: *mut lua_State) -> c_int {
    // SAFETY: the call is running, and has room for this one value.
    unsafe { lua_pushvalue(l, FIRST_UPVALUE) };
    1
}

/// Whether to show the value on top of the stack calls a function of Rust or C that a script has chosen. Luau stops one of its own at the end of a run,
/// but not such a one.
///
/// # Safety
/// `l` must be running a call, with a value on its stack and room for two more.
pub(crate) unsafe fn is_shown_by_foreign_function(l: *mut lua_State) -> bool {
    // SAFETY: as above.
    unsafe {
        let top = lua_gettop(l);
        if lua_getmetatable(l, -1) == 0 {
            return false;
        }
        let is_foreign = match lua_rawgetfield(l, -1, c"__tostring".as_ptr()) {
            LUA_TNIL => false,
            LUA_TFUNCTION => lua_tocfunction(l, -1)
                .is_some_and(|function| !ptr::fn_addr_eq(function, show_text_of_error as lua_CFunction)),
            // Anything else can be called too if it has a `__call`.
            _ => true,
        };
        lua_settop(l, top);
        is_foreign
    }
}

/// Raises the table below the text on top of the stack, as an error that shows as that text.
///
/// # Safety
/// `l` must be running a call, with these two on its stack and room for one more value.
unsafe fn raise_table(l: *mut lua_State) -> ! {
    // SAFETY: as above.
    unsafe {
        lua_pushcclosurek(l, Some(show_text_of_error), c"__tostring".as_ptr(), 1, None);
        // Each error has its own metatable, so there is none that scripts could change for all.
        lua_createtable(l, 0, 1);
        lua_insert(l, -2);
        lua_setfield(l, -2, c"__tostring".as_ptr());
        lua_setmetatable(l, -2);
        lua_error(l)
    }
}

/// # Safety
/// `l` must be running a call, with room for this one value.
#[inline]
unsafe fn push_text(l: *mut lua_State, text: &[u8]) {
    // SAFETY: as above. Luau copies the text.
    unsafe { lua_pushlstring(l, text.as_ptr().cast(), text.len()) };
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

/// As [`raise`], for an error on its way between VMs. A table goes as its text.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
pub(crate) unsafe fn raise_failure_with_place(l: *mut lua_State, failure: &Failure) -> ! {
    // SAFETY: as above.
    unsafe {
        luaL_where(l, 1);
        push_failure_value(l, failure);
        lua_concat(l, 2);
        lua_error(l)
    }
}

/// Pushes the error as it is, or the text of one that is a table.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
pub(crate) unsafe fn push_failure_value(l: *mut lua_State, failure: &Failure) {
    // SAFETY: as above.
    unsafe {
        match failure {
            Failure::Value(value) | Failure::Shown { text: value, .. } => value.push_one(l),
            Failure::Fixed(text) => push_text(l, text.as_bytes()),
            Failure::Full(_) | Failure::TooMany(_) => {
                push_text(l, failure.to_string().as_bytes());
            }
        }
    }
}

/// Pushes a message after the line of the script that made the running call.
///
/// # Safety
/// `l` must be running a call, with room for two values.
unsafe fn push_with_place(l: *mut lua_State, message: &str) {
    // SAFETY: as above.
    unsafe {
        luaL_where(l, 1);
        push_text(l, message.as_bytes());
        lua_concat(l, 2);
    }
}

/// Nothing if it is something else.
///
/// # Safety
/// The index must be one that `l` allows.
pub(crate) unsafe fn any_integer_at(l: *mut lua_State, index: c_int) -> Option<Integer> {
    // SAFETY: as above.
    Kind::ALL
        .into_iter()
        .find_map(|kind| unsafe { integer_at(l, kind, index) })
}

/// Nothing if it is something else, an integer of the other kind too.
///
/// # Safety
/// The index must be one that `l` allows.
#[inline]
pub(crate) unsafe fn integer_at(l: *mut lua_State, kind: Kind, index: c_int) -> Option<Integer> {
    // SAFETY: as above.
    let stored = unsafe {
        if lua_lightuserdatatag(l, index) != kind as c_int {
            return None;
        }
        lua_tolightuserdata(l, index)
    };
    Some(Integer::from_stored(kind, stored.addr() as u64))
}

/// # Safety
/// `l` must have room for one value. The VM must know the types: see `integer::add_types`.
#[inline]
pub(crate) unsafe fn push_integer(l: *mut lua_State, integer: Integer) {
    const { assert!(size_of::<usize>() == size_of::<u64>()) };
    let stored = ptr::without_provenance_mut(integer.stored() as usize);
    // SAFETY: as above. Luau never follows this pointer.
    unsafe { lua_pushlightuserdatatagged(l, stored, integer.kind() as c_int) };
}

/// # Safety
/// There must be a string at this index of `l`.
pub(crate) unsafe fn text_at(l: *mut lua_State, index: c_int) -> String {
    // SAFETY: as above, and the bytes are copied while the string is still there.
    String::from_utf8_lossy(unsafe { bytes_at(l, index) }).into_owned()
}

/// # Safety
/// There must be a string at this index of `l`, which must stay there while the bytes are in use.
pub(crate) unsafe fn bytes_at<'a>(l: *mut lua_State, index: c_int) -> &'a [u8] {
    let mut size = 0;
    // SAFETY: it is a string, so this neither changes it nor returns null.
    unsafe { slice::from_raw_parts(lua_tolstring(l, index, &mut size).cast(), size) }
}

/// Luau reads whatever is in memory for an index outside these. Costs nothing for a constant.
#[inline]
fn check_index(argument: c_int) {
    assert!(
        (1..=LUA_MINSTACK).contains(&argument),
        "no argument {argument}"
    );
}

#[derive(Clone, Copy)]
pub(crate) struct NativeFunction {
    /// Runs when a script calls the function.
    pub call: lua_CFunction,
    /// Runs when the coroutine goes on after `call` suspended it. `None` if it never does.
    pub resume: Option<lua_Continuation>,
}

/// Makes a Rust function one that Luau can call. It must be set with [`set_function`].
///
/// It cannot capture anything, so that a call to it goes straight to its code.
pub(crate) fn c_function<F>(function: F) -> NativeFunction
where
    F: for<'call> Fn(State<'call>) -> Returned<'call> + 'static,
{
    forget_function(function);
    NativeFunction {
        call: call::<F>,
        resume: None,
    }
}

/// Like [`c_function`], for one that only starts what the script then waits for.
pub(crate) fn async_c_function<F>(function: F) -> NativeFunction
where
    F: Fn(&State<'_>) -> Call + 'static,
{
    forget_function(function);
    NativeFunction {
        call: start::<F>,
        resume: Some(finish_wait_for_call),
    }
}

/// [`forgotten`] finds the function again.
fn forget_function<F>(function: F) {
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
    mem::forget(function);
}

/// # Safety
/// `F` must have no size, and a value of it must have been forgotten.
unsafe fn forgotten<F: 'static>() -> &'static F {
    // SAFETY: the forgotten value has no size, so it is at every aligned address.
    unsafe { NonNull::<F>::dangling().as_ref() }
}

/// Sets a function in a table. The function keeps its name as its first upvalue, for
/// [`State::function_name`].
///
/// `table` is -2 for a table on top of the stack, or a pseudo-index such as `LUA_GLOBALSINDEX`.
///
/// # Safety
/// `l` must be running a protected call, with room for two values. `table` must be one of these, with
/// a table there, and `function` must be sound to call from any script.
pub(crate) unsafe fn set_function(
    l: *mut lua_State,
    table: c_int,
    name: &CStr,
    function: NativeFunction,
) {
    // SAFETY: as above. The name may be temporary: `lua_pushcclosurek` makes a string of Luau's own
    // from it, with `luaS_new`. `the_name_of_a_function_may_be_temporary` drops one.
    unsafe {
        lua_pushstring(l, name.as_ptr());
        lua_pushcclosurek(l, Some(function.call), name.as_ptr(), 1, function.resume);
        lua_setfield(l, table, name.as_ptr());
    }
}

/// What Luau calls for a registered `F`.
///
/// # Safety
/// `F` must have no size, and a value of it must have been forgotten.
unsafe extern "C-unwind" fn call<F>(l: *mut lua_State) -> c_int
where
    F: for<'call> Fn(State<'call>) -> Returned<'call> + 'static,
{
    // SAFETY: as above.
    let function = unsafe { forgotten::<F>() };
    abort_on_panic(|| function(State(l, PhantomData)).0)
}

/// What Luau calls for an async `F`.
///
/// # Safety
/// As for [`call`].
unsafe extern "C-unwind" fn start<F: Fn(&State<'_>) -> Call + 'static>(l: *mut lua_State) -> c_int {
    // SAFETY: as above, and `l` is running this call.
    unsafe {
        let call = abort_on_panic(|| forgotten::<F>()(&State(l, PhantomData)));
        // Its arguments stay on the stack: the call borrows texts among them.
        wait_for_call(l, call)
    }
}

/// Runs what is left to do when the call of an async function has finished.
///
/// # Safety
/// `l` must be running a call, with the stack that this `finish` is for. For a call of a worker, that is just the arguments of the call.
/// For any other, it is empty.
pub(crate) unsafe fn finish_call(l: *mut lua_State, finish: Finish) -> c_int {
    abort_on_panic(|| finish(State(l, PhantomData)).0)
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
/// Needed before `std::process::exit`, which on Windows can end the process without that. It depends on which C
/// library the program is linked with.
pub fn flush_output() {
    // SAFETY: needs nothing.
    unsafe { flush_stdout() };
}

/// Writes out what scripts have printed, and holds up all that other threads print or write to stdout and stderr until this is dropped. So
/// a question at the terminal stays as it is while the workers of a script go on. What does not go through `stdout` and `stderr` of Rust or C is not held
/// up, such as a program that a script has started, or a write to the terminal as a file.
pub struct HeldOutput {
    _rust: (StdoutLock<'static>, StderrLock<'static>),
}

impl HeldOutput {
    pub fn new() -> Self {
        let rust = (io::stdout().lock(), io::stderr().lock());
        // SAFETY: needs nothing. `drop` runs on the same thread, because the locks of Rust stay on theirs.
        unsafe { lock_output() };
        flush_output();
        Self { _rust: rust }
    }
}

impl Default for HeldOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for HeldOutput {
    fn drop(&mut self) {
        // SAFETY: `new` has locked it, on this thread.
        unsafe { unlock_output() };
    }
}

/// Luau's `print`, but it writes each line in one piece, because the scripts of several threads can print.
pub(crate) const PRINT: NativeFunction = NativeFunction {
    call: print,
    resume: None,
};

unsafe extern "C-unwind" fn print(l: *mut lua_State) -> c_int {
    // SAFETY: called by Luau, which gives each call room for a few values. The texts stay on the stack until they are written.
    unsafe {
        let count = lua_gettop(l);
        for index in 1..=count {
            luaL_tolstring(l, index, ptr::null_mut());
            lua_replace(l, index);
            // What shows the next one can be a function of Rust, and nothing is printed after the end.
            raise_if_over(l, l);
        }
        let (texts, sizes): (Vec<_>, Vec<_>) = (1..=count)
            .map(|index| bytes_at(l, index))
            .map(|text| (text.as_ptr().cast(), text.len()))
            .unzip();
        write_line(texts.as_ptr(), sizes.as_ptr(), texts.len());
    }
    0
}

/// Ends the process, and gives what scripts have printed 5 seconds to get out.
#[cold]
#[expect(clippy::disallowed_methods, reason = "the process ends")]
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
