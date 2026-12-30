use std::{
    any::Any,
    borrow::Cow,
    collections::TryReserveError,
    ffi::{CStr, c_int, c_void},
    fmt::{self, Display, Write as _},
    marker::PhantomData,
    mem, process, ptr, slice,
    sync::mpsc,
    thread,
    time::Duration,
};

use luau_sys::*;
use neoc_module::{forget_function, forgotten_function};

use crate::{
    integer::{Integer, Kind},
    memory,
    object::{self, Owned, Stored},
    place::line_of_caller,
    schedule::{Call, Finish},
    tasks::{coroutine_of_results, wait_for_call, with_tasks},
    time::{self, Timespec},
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
pub struct State<'call>(*mut lua_State, PhantomData<&'call ()>);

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

    /// Keeps the first argument, for the host to look at once the script is over. Gives its reference in the registry, and the main state.
    #[cfg(test)]
    pub(crate) fn keep_first(&self) -> (*mut lua_State, c_int) {
        // SAFETY: the call is running.
        unsafe { (lua_mainthread(self.0), lua_ref(self.0, 1)) }
    }

    #[cfg(test)]
    pub(crate) fn collect(&self) {
        // SAFETY: the call is running.
        unsafe { crate::limits::collect(self.0) }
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

    /// Whether a script passed `nil`, or nothing at all.
    #[inline]
    pub(crate) fn is_missing(&self, argument: c_int) -> bool {
        matches!(self.luau_type(argument), LUA_TNONE | LUA_TNIL)
    }

    /// The texts in a table at the places from 1 to its length, `rawlen` in Luau, so without a metamethod. Anything else at one of them, also `nil`,
    /// is an error. Other keys do not count. `read` makes the result of each, and gets its place too.
    pub(crate) fn texts<T>(
        &self,
        argument: c_int,
        mut read: impl FnMut(c_int, &'call [u8]) -> T,
    ) -> Vec<T> {
        if !self.is_table(argument) {
            self.refuse_type(argument, c"table");
        }
        // SAFETY: it is a table.
        let count = unsafe { lua_objlen(self.0, argument) };
        let mut results = Vec::new();
        self.expect_memory(results.try_reserve_exact(count as usize));
        results.extend((1..=count).map(|place| read(place, self.text_in_table(argument, place))));
        results
    }

    /// Puts a copy in place of a list that a script passed, so that it cannot change what a call has read from there. The copy only has the
    /// items, because a table can have room for many more.
    ///
    /// # Safety
    /// The argument must be a table.
    pub(crate) unsafe fn replace_table_by_copy(&self, argument: c_int) {
        // SAFETY: it is a table, and the call has room for two more values.
        unsafe {
            let count = lua_objlen(self.0, argument);
            lua_createtable(self.0, count, 0);
            for place in 1..=count {
                lua_rawgeti(self.0, argument, place);
                lua_rawseti(self.0, -2, place);
            }
            lua_replace(self.0, argument);
        }
    }

    /// Raises an error if Rust got no memory for what a script passed. Without this, the program would end.
    pub(crate) fn expect_memory(&self, reserved: Result<(), TryReserveError>) {
        if reserved.is_err() {
            self.raise(NO_MEMORY);
        }
    }

    /// The argument must be a table.
    fn text_in_table(&self, argument: c_int, place: c_int) -> &'call [u8] {
        // SAFETY: it is a table, and the call has room for this one value.
        if unsafe { lua_rawgeti(self.0, argument, place) } != LUA_TSTRING {
            // SAFETY: the value is there, and Luau's names of types are texts that end in 0.
            let found = unsafe { CStr::from_ptr(luaL_typename(self.0, -1)) };
            let found = found.to_string_lossy();
            self.refuse(
                argument,
                format_args!("string expected at {place}, got {found}"),
            )
        }
        // SAFETY: it is a text. No script changes the table while the call has it, so the table keeps the text, which never
        // moves or changes, until the call ends. Even a table with weak values does, because Luau counts texts as values.
        unsafe {
            let text = bytes_at(self.0, -1);
            lua_settop(self.0, -2);
            text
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
    pub(crate) fn is_table(&self, argument: c_int) -> bool {
        self.luau_type(argument) == LUA_TTABLE
    }

    #[inline]
    fn luau_type(&self, argument: c_int) -> c_int {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { lua_type(self.0, argument) }
    }

    /// Nothing if it is something else.
    pub(crate) fn integer(&self, argument: c_int) -> Option<Integer> {
        Kind::ALL
            .into_iter()
            .find_map(|kind| self.integer_of(kind, argument))
    }

    /// Nothing if it is something else, an integer of the other kind too.
    #[inline]
    pub(crate) fn integer_of(&self, kind: Kind, argument: c_int) -> Option<Integer> {
        check_index(argument);
        // SAFETY: as in `number`.
        let stored = unsafe {
            if lua_lightuserdatatag(self.0, argument) != kind as c_int {
                return None;
            }
            lua_tolightuserdata(self.0, argument)
        };
        Some(Integer::from_stored(kind, stored.addr() as u64))
    }

    /// What Rust has put in a userdata with this tag. Nothing if it is something else.
    ///
    /// # Safety
    /// Only [`return_kept_userdata`](Self::return_kept_userdata) with a `T` may make those with this tag.
    pub(crate) unsafe fn userdata<T: Copy>(&self, tag: c_int, argument: c_int) -> Option<T> {
        check_index(argument);
        // SAFETY: as in `number`, and as above.
        unsafe {
            lua_touserdatatagged(self.0, argument, tag)
                .cast::<T>()
                .as_ref()
        }
        .copied()
    }

    /// Nothing if it is something else, an object of another type too.
    #[inline]
    pub(crate) fn object<T: 'static>(&self, argument: c_int) -> Option<&'call Owned<T>> {
        check_index(argument);
        // SAFETY: as in `number`. Nothing here removes an argument, so it is there until the call ends.
        unsafe { object::owned(self.0, argument) }
    }

    /// What [`Self::return_step`] kept for the function that is running.
    pub(crate) fn kept_for_step<T: 'static>(&self) -> &'call Owned<T> {
        // SAFETY: the call is running, and Luau has nothing at the index of an upvalue that is not there. The function keeps it, and
        // the call keeps the function.
        unsafe { object::owned(self.0, FIRST_UPVALUE - 1) }
            .expect("only `return_step` sets the function")
    }

    /// Of any type.
    pub(crate) fn is_object(&self, argument: c_int) -> bool {
        check_index(argument);
        // SAFETY: as above.
        unsafe { object::stored(self.0, argument) }.is_some()
    }

    /// Nothing if it is something else.
    pub(crate) fn timespec(&self, kind: time::Kind, argument: c_int) -> Option<Timespec> {
        check_index(argument);
        // SAFETY: as in `number`.
        unsafe { time::read(self.0, argument, kind) }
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
    pub(crate) fn type_name(&self, argument: c_int) -> Cow<'static, str> {
        check_index(argument);
        // SAFETY: as in `number`. The name is a text that ends in 0, and is copied at once.
        let name = unsafe { CStr::from_ptr(luaL_typename(self.0, argument)) };
        text_if_room(name.to_string_lossy())
    }

    /// As Luau's `tostring` writes a light userdata without a metatable. Nothing for any other value.
    pub(crate) fn text_of_light_userdata(&self, argument: c_int) -> Option<String> {
        check_index(argument);
        // SAFETY: as in `number`.
        let address = unsafe {
            if lua_type(self.0, argument) != LUA_TLIGHTUSERDATA {
                return None;
            }
            lua_encodepointer(self.0, lua_topointer(self.0, argument).addr())
        };
        let name = self.type_name(argument);
        let text = try_text(format_args!("{name}: 0x{address:016x}"));
        Some(text.unwrap_or_else(|| self.raise(NO_MEMORY)))
    }

    /// For what an async function returns: drops this once the turn is over that the coroutine gets with the result, or at once if it gets none,
    /// because it was closed. So a script that has not used the result by then never will. The destructor must not panic.
    pub fn keep_for_turn(&self, value: impl Any) {
        // SAFETY: the call is running, and this asks Luau for nothing.
        unsafe { with_tasks(self.0, |tasks| tasks.kept = Some(Box::new(value))) };
    }

    #[inline]
    pub fn return_number(self, number: f64) -> Returned<'call> {
        // SAFETY: the call is running, and has room for this one value.
        unsafe { lua_pushnumber(self.0, number) };
        Returned(1, PhantomData)
    }

    /// Returns what `push` leaves on the stack.
    ///
    /// # Safety
    /// `push` must be sound for a running call, and return how many values it pushed.
    pub(crate) unsafe fn return_pushed(
        self,
        push: impl FnOnce(*mut lua_State) -> c_int,
    ) -> Returned<'call> {
        Returned(push(self.0), PhantomData)
    }

    /// The VM must know the types: see `integer::add_types`.
    #[inline]
    pub(crate) fn return_integer(self, integer: Integer) -> Returned<'call> {
        const { assert!(size_of::<usize>() == size_of::<u64>()) };
        let stored = ptr::without_provenance_mut(integer.stored() as usize);
        // SAFETY: as in `return_number`. Luau never follows this pointer.
        unsafe { lua_pushlightuserdatatagged(self.0, stored, integer.kind() as c_int) };
        Returned(1, PhantomData)
    }

    /// The one userdata that the VM keeps under this key of its registry, for [`userdata`](Self::userdata). It has no
    /// metatable, and gets this value when it is first asked for.
    ///
    /// # Safety
    /// Only this may make userdata with this tag, always with the same `T`, and the tag may have no destructor.
    pub(crate) unsafe fn return_kept_userdata<T: Copy>(
        self,
        tag: c_int,
        key: &CStr,
        value: T,
    ) -> Returned<'call> {
        // SAFETY: the call is running, and has room for a few values. Luau aligns the memory for any type of C.
        unsafe {
            if lua_getfield(self.0, LUA_REGISTRYINDEX, key.as_ptr()) == LUA_TNIL {
                lua_newuserdatatagged(self.0, size_of::<T>(), tag)
                    .cast::<T>()
                    .write(value);
                lua_pushvalue(self.0, -1);
                lua_setfield(self.0, LUA_REGISTRYINDEX, key.as_ptr());
            }
        }
        Returned(1, PhantomData)
    }

    /// Gives an object another metatable. The arguments must be one, and a table.
    pub(crate) fn return_object_with_metatable(
        self,
        object: c_int,
        metatable: c_int,
    ) -> Returned<'call> {
        assert!(self.is_object(object) && self.is_table(metatable));
        // SAFETY: the call is running, and has room for these two values. What is in an object is found by its tag and its own `id`, never by its
        // metatable.
        unsafe {
            lua_pushvalue(self.0, object);
            lua_pushvalue(self.0, metatable);
            lua_setmetatable(self.0, -2);
        }
        Returned(1, PhantomData)
    }

    /// A new userdata without content. The argument is its metatable, which must be a table.
    pub(crate) fn return_empty_userdata(self, metatable: c_int) -> Returned<'call> {
        assert!(self.is_table(metatable));
        // SAFETY: the call is running, and has room for these two values. No tag has 0, so nothing here takes this one for
        // something else.
        unsafe {
            lua_newuserdatatagged(self.0, 0, 0);
            lua_pushvalue(self.0, metatable);
            lua_setmetatable(self.0, -2);
        }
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
                self.raise(format_args!("attempt to concatenate {a} with {b}"))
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
            self.raise(format_args!(
                "{} texts are too many for a table",
                texts.len()
            ))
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

    /// The function for each step of a loop over the first argument, which it keeps, and `kept` too.
    pub(crate) fn return_step<T: 'static>(self, step: lua_CFunction, kept: T) -> Returned<'call> {
        // SAFETY: the call is running, and has room for a few values. A `Vm` prepares its state for objects.
        unsafe {
            // As in `set_function`.
            lua_pushstring(self.0, c"for".as_ptr());
            object::push(self.0, kept);
            lua_pushvalue(self.0, 1);
            lua_pushcclosurek(self.0, Some(step), c"for".as_ptr(), 3, None);
        }
        Returned(1, PhantomData)
    }

    pub(crate) fn return_timespec(self, kind: time::Kind, value: Timespec) -> Returned<'call> {
        // SAFETY: the call is running, and has room for a few values.
        unsafe { time::push(self.0, kind, value) };
        Returned(1, PhantomData)
    }

    #[inline]
    pub(crate) fn return_nothing(self) -> Returned<'call> {
        Returned(0, PhantomData)
    }

    /// For [`plain data`](crate::native::data), which needs more of Luau than this type has. The call is running.
    pub(crate) fn as_raw(&self) -> *mut lua_State {
        self.0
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
        first: impl FnOnce(Self) -> Returned<'call>,
        second: impl FnOnce(Self) -> Returned<'call>,
    ) -> Returned<'call> {
        let count = first(Self(self.0, PhantomData)).0;
        // Both can be pairs themselves, so there is no end to what `first` can leave on the stack.
        // SAFETY: the call is running.
        unsafe { luaL_checkstack(self.0, LUA_MINSTACK, c"results".as_ptr()) };
        Returned(count + second(self).0, PhantomData)
    }

    /// The results of `give` for each item, one after the other. Only for a few items: nothing makes room on the stack.
    #[inline]
    pub(crate) fn return_each<T>(
        self,
        items: impl Iterator<Item = T>,
        give: impl Fn(Self, T) -> Returned<'call>,
    ) -> Returned<'call> {
        let count = items.map(|item| give(Self(self.0, PhantomData), item).0);
        Returned(count.sum(), PhantomData)
    }

    /// A table with what `give` returns, each under the name at its place. What has no name is an error.
    pub(crate) fn return_named(
        self,
        names: &[&CStr],
        give: impl FnOnce(Self) -> Returned<'call>,
    ) -> Returned<'call> {
        let count = give(Self(self.0, PhantomData)).0;
        if usize::try_from(count) != Ok(names.len()) {
            self.raise(format_args!("{count} results for {} names", names.len()))
        }
        // SAFETY: the call is running, and this makes room for the table and a copy of each result. The results are on top of the stack.
        unsafe {
            luaL_checkstack(self.0, 2, c"results".as_ptr());
            lua_createtable(self.0, 0, count);
            for (place, name) in names.iter().enumerate() {
                lua_pushvalue(self.0, place as c_int - count - 1);
                lua_setfield(self.0, -2, name.as_ptr());
            }
            // In place of the results. Other values of the same call can be below them.
            lua_insert(self.0, -count - 1);
            lua_settop(self.0, -count - 1);
        }
        Returned(1, PhantomData)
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
    pub fn raise(&self, message: impl Display) -> ! {
        // SAFETY: the call is running, and has room for these two values.
        unsafe { raise(self.0, message) }
    }

    /// Raises just this text, without the line of the call.
    pub(crate) fn raise_as_it_is(&self, message: &str) -> ! {
        // SAFETY: the call is running, and has room for this one value.
        unsafe { raise_text(self.0, message.as_bytes()) }
    }

    /// Raises an error that says which argument is wrong, in the words of Luau's own.
    pub(crate) fn refuse(&self, argument: c_int, expected: impl Display) -> ! {
        let name = self.function_name();
        self.raise(format_args!(
            "invalid argument #{argument} to '{name}' ({expected})"
        ))
    }

    /// Raises an error that says which type an argument should have, in Luau's own words.
    pub(crate) fn refuse_type(&self, argument: c_int, expected: &CStr) -> ! {
        check_index(argument);
        if self.is_object(argument) {
            self.refuse_namesake(argument, expected);
        }
        // SAFETY: the call is running, and the index is one Luau allows. Luau copies the text.
        unsafe { luaL_typeerrorL(self.0, argument, expected.as_ptr()) }
    }

    /// For an object whose type has the name that was expected, such as a `Duration` of another module: without this, the error would
    /// be "Duration expected, got Duration". Returns for any other. The argument must be there.
    ///
    /// Some functions that refuse a type, such as the methods of a duration of Lute, have no name for [`Self::function_name`]. So this
    /// leaves the name to Luau, as `luaL_typeerrorL` does.
    #[cold]
    fn refuse_namesake(&self, argument: c_int, expected: &CStr) {
        // SAFETY: as above. The name, which is the `__type` of the metatable, ends in 0, and Luau keeps it while the argument is there.
        // Comparing it takes no memory.
        let found = unsafe { CStr::from_ptr(luaL_typename(self.0, argument)) };
        if found == expected {
            let message = try_text(format_args!(
                "this {} is of another module, which has a type of its own. Convert it by its value\0",
                expected.to_string_lossy()
            ));
            let Some(message) = message else {
                self.raise(NO_MEMORY)
            };
            // SAFETY: the call is running, and has room for these values. The text ends in 0, and Luau copies it.
            unsafe { luaL_argerrorL(self.0, argument, message.as_ptr().cast()) }
        }
    }

    /// Raises a table with the code and the message, which shows as the message at the line of the
    /// call.
    pub(crate) fn raise_with_code(&self, code: &str, message: &str) -> ! {
        self.raise_with_fields(code, message, |_| {})
    }

    /// As [`Self::raise_with_code`], with what `add_fields` puts into the table, which is on top of the stack for it. The
    /// code and the message replace any with their names.
    pub(crate) fn raise_with_fields(
        &self,
        code: &str,
        message: &str,
        add_fields: impl FnOnce(*mut lua_State),
    ) -> ! {
        let l = self.0;
        // SAFETY: the call is running, and has room for the few values pushed here. Each index is
        // of a table made here.
        unsafe {
            lua_createtable(l, 0, 2);
            add_fields(l);
            push_text(l, code.as_bytes());
            lua_setfield(l, -2, c"code".as_ptr());
            push_text(l, message.as_bytes());
            lua_setfield(l, -2, c"message".as_ptr());

            // Each error has its own metatable, so there is none that scripts could change for all.
            lua_createtable(l, 0, 1);
            push_with_place(l, message);
            lua_pushcclosurek(l, Some(show_coded_error), c"__tostring".as_ptr(), 1, None);
            lua_setfield(l, -2, c"__tostring".as_ptr());
            lua_setmetatable(l, -2);
            lua_error(l)
        }
    }

    /// The name that this function was registered with.
    pub(crate) fn function_name(&self) -> Cow<'_, str> {
        // SAFETY: the call is running.
        unsafe { function_name_at(self.0) }
    }

    /// To keep it for longer than the call.
    pub(crate) fn copy_of_function_name(&self) -> String {
        try_copy_text(&self.function_name()).unwrap_or_else(|| self.raise(NO_MEMORY))
    }

    /// The pointer at this place of what [`set_function_with_data`] gave this function, or null.
    #[inline]
    pub(crate) fn data(&self, place: c_int) -> *const c_void {
        // SAFETY: the call is running. Luau has nothing at this index for a function without data.
        unsafe { lua_touserdata(self.0, FIRST_UPVALUE - 1 - place) }
    }
}

/// As [`State::function_name`], for code that only has the raw state.
///
/// # Safety
/// `l` must be running a call of a function that [`set_function`] or `return_step` has made, and `'a` must end with it.
pub(crate) unsafe fn function_name_at<'a>(l: *mut lua_State) -> Cow<'a, str> {
    // SAFETY: as above, so the first upvalue is a text. The function keeps it, and Luau keeps the function until the call ends.
    String::from_utf8_lossy(unsafe { bytes_at(l, FIRST_UPVALUE) })
}

/// The `__tostring` of an error from [`State::raise_with_fields`]. Its text is its first upvalue. [`text_of_coded_error`] knows
/// these errors by it, so nothing else may use it.
unsafe extern "C-unwind" fn show_coded_error(l: *mut lua_State) -> c_int {
    // SAFETY: the call is running, and has room for this one value.
    unsafe { lua_pushvalue(l, FIRST_UPVALUE) };
    1
}

/// How an error from [`State::raise_with_fields`] shows itself. `None` for any other value.
///
/// # Safety
/// `l` must be running a call with a value at this index, and with room for three more.
pub(crate) unsafe fn text_of_coded_error(l: *mut lua_State, index: c_int) -> Option<Vec<u8>> {
    // SAFETY: as above. Nothing but `raise_with_fields` uses that function, which gives it a text.
    unsafe {
        let top = lua_gettop(l);
        let mut text = None;
        if lua_getmetatable(l, index) != 0 {
            lua_rawgetfield(l, -1, c"__tostring".as_ptr());
            if lua_tocfunction(l, -1).is_some_and(|function| {
                ptr::fn_addr_eq(function, show_coded_error as lua_CFunction)
            }) {
                lua_getupvalue(l, -1, 1);
                text = Some(copy_of_error(bytes_at(l, -1)));
            }
        }
        lua_settop(l, top);
        text
    }
}

/// What takes the place of an error that there is no memory for. Luau's words.
pub(crate) const NO_MEMORY: &str = "not enough memory";

/// What the message shows, or [`NO_MEMORY`] if there is no memory for it.
pub(crate) fn text_if_room(message: impl Display) -> Cow<'static, str> {
    try_text(message).map_or(NO_MEMORY.into(), Cow::from)
}

/// Nothing if there is no memory for it. `format!` and `to_string` would end the program then.
pub(crate) fn try_text(message: impl Display) -> Option<String> {
    struct Text {
        text: String,
        is_whole: bool,
    }

    impl fmt::Write for Text {
        fn write_str(&mut self, part: &str) -> fmt::Result {
            if self.text.try_reserve(part.len()).is_err() {
                self.is_whole = false;
                return Err(fmt::Error);
            }
            self.text.push_str(part);
            Ok(())
        }
    }

    let mut text = Text {
        text: String::new(),
        is_whole: true,
    };
    // A message can also fail by itself. Then what it wrote before is all there is.
    let _ = write!(text, "{message}");
    text.is_whole.then_some(text.text)
}

/// A script can raise a text that is so long that the system has no memory for a copy.
fn copy_of_error(text: &[u8]) -> Vec<u8> {
    try_copy(text).unwrap_or_else(|| NO_MEMORY.into())
}

/// The same as [`try_copy`].
pub(crate) fn try_copy_text(text: &str) -> Option<String> {
    let mut copy = String::new();
    copy.try_reserve_exact(text.len()).ok()?;
    copy.push_str(text);
    Some(copy)
}

/// Nothing if there is no memory for it. What a script has can be of any size.
pub(crate) fn try_copy(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(bytes.len()).ok()?;
    copy.extend_from_slice(bytes);
    Some(copy)
}

/// What scripts and people are told of an error, as in Lute: a text, also a number. Errors of Rust functions are texts in Lute. Here they are tables, of which this returns what they show.
///
/// # Safety
/// `l` must be running a call, with room for a few values. The index must be positive.
pub(crate) unsafe fn text_of_error(l: *mut lua_State, index: c_int) -> Option<Vec<u8>> {
    // SAFETY: as above.
    unsafe {
        match lua_type(l, index) {
            // Puts the text of a number in its place.
            LUA_TSTRING | LUA_TNUMBER => {
                luaL_checklstring(l, index, &mut 0);
                Some(copy_of_error(bytes_at(l, index)))
            }
            LUA_TTABLE => text_of_coded_error(l, index),
            _ => None,
        }
    }
}

/// # Safety
/// `l` must be running a call, with room for this one value.
#[inline]
pub(crate) unsafe fn push_text(l: *mut lua_State, text: &[u8]) {
    // SAFETY: as above. Luau copies the text.
    unsafe { lua_pushlstring(l, text.as_ptr().cast(), text.len()) };
}

/// Raises an error with just this text, such as one that has a line already.
///
/// # Safety
/// `l` must be running a call, with room for one value.
pub(crate) unsafe fn raise_text(l: *mut lua_State, text: &[u8]) -> ! {
    // SAFETY: as above.
    unsafe {
        push_text(l, text);
        lua_error(l)
    }
}

/// Raises an error at the line of the script that made the running call.
///
/// # Safety
/// `l` must be running a call, with room for two values.
pub(crate) unsafe fn raise(l: *mut lua_State, message: impl Display) -> ! {
    let message = text_if_room(message);
    // SAFETY: as above.
    unsafe {
        push_with_place(l, &message);
        lua_error(l)
    }
}

/// Pushes a message after the line of the script that made the running call, or that waits for what this returns.
///
/// # Safety
/// `l` must be running a call, with room for two values.
unsafe fn push_with_place(l: *mut lua_State, message: &str) {
    // SAFETY: as above.
    unsafe {
        match coroutine_of_results(l) {
            Some(coroutine) => push_text(l, &line_of_caller(coroutine)),
            None => luaL_where(l, 1),
        }
        push_text(l, message.as_bytes());
        lua_concat(l, 2);
    }
}

/// # Safety
/// There must be a string at this index of `l`.
pub(crate) unsafe fn text_at(l: *mut lua_State, index: c_int) -> String {
    // SAFETY: as above, and the bytes are copied while the string is still there.
    String::from_utf8_lossy(unsafe { bytes_at(l, index) }).into_owned()
}

/// # Safety
/// There must be a string at this index of `l`. Something that Luau's collector sees, such as this index or a table that is
/// in use, must have it while the bytes are in use.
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
    /// Runs when the coroutine goes on after `call` suspended it. `None` if it never suspends it, or if what the coroutine is resumed with are its results, as for async functions.
    pub resume: Option<lua_Continuation>,
}

/// Makes a Rust function one that Luau can call. It must be set with [`set_function`].
///
/// It cannot capture anything, so that a call to it goes straight to its code.
pub(crate) const fn c_function<F>(function: F) -> NativeFunction
where
    F: for<'call> Fn(State<'call>) -> Returned<'call> + 'static,
{
    // `call` finds it.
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
        resume: None,
    }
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
    // SAFETY: as above.
    unsafe { set_function_with_data(l, table, name, &[], function) }
}

/// Like [`set_function`], for a function that finds the pointers with [`State::data`]. Scripts cannot reach them. The name is the first
/// upvalue, where [`State::function_name`] finds it, and then the data.
///
/// # Safety
/// As for [`set_function`], with room for a value for each pointer, and two more.
pub(crate) unsafe fn set_function_with_data(
    l: *mut lua_State,
    table: c_int,
    name: &CStr,
    data: &[*const c_void],
    function: NativeFunction,
) {
    // SAFETY: as above. The name may be temporary: `lua_pushcclosurek` makes a string of Luau's own
    // from it, with `luaS_new`. `the_name_of_a_function_may_be_temporary` drops one.
    unsafe {
        lua_pushstring(l, name.as_ptr());
        for pointer in data {
            lua_pushlightuserdatatagged(l, pointer.cast_mut(), 0);
        }
        let upvalues = 1 + data.len() as c_int;
        lua_pushcclosurek(
            l,
            Some(function.call),
            name.as_ptr(),
            upvalues,
            function.resume,
        );
        lua_setfield(l, table, name.as_ptr());
    }
}

/// What Luau calls for a registered `F`.
///
/// # Safety
/// [`forget_function`] must have been called with an `F`.
unsafe extern "C-unwind" fn call<F>(l: *mut lua_State) -> c_int
where
    F: for<'call> Fn(State<'call>) -> Returned<'call> + 'static,
{
    // SAFETY: as above.
    let function = unsafe { forgotten_function::<F>() };
    abort_on_panic(|| function(State(l, PhantomData)).0)
}

/// What Luau calls for an async `F`.
///
/// # Safety
/// As for [`call`].
unsafe extern "C-unwind" fn start<F: Fn(&State<'_>) -> Call + 'static>(l: *mut lua_State) -> c_int {
    // SAFETY: as above, and `l` is running this call.
    unsafe {
        let call = abort_on_panic(|| forgotten_function::<F>()(&State(l, PhantomData)));
        wait_for_call(l, call)
    }
}

/// Runs what is left to do when the call of an async function has finished.
///
/// # Safety
/// `l` must be running a call, with an empty stack.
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
