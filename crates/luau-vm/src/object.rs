//! Rust values that scripts hold, as userdata.
//!
//! A userdata with the tag [`tags::userdata::OBJECT`] has a [`Stored`] in it. Only this file makes such userdata, and all `unsafe`
//! code for them is here. A `RefCell` says whether somebody uses the value already. The objects of native modules are stored the same way, see
//! `native/objects.rs`.

use std::{
    any::{Any, TypeId, type_name},
    borrow::Cow,
    cell::{BorrowMutError, Ref, RefCell, RefMut},
    ffi::{CString, c_int, c_void},
    fmt::Display,
    hash::{Hash, Hasher},
    mem::{self, ManuallyDrop},
    ptr,
    str::Chars,
    thread,
};

use luau_sys::*;

use crate::{
    integer::add_types,
    loops::{Loops, start_function},
    memory::collect_if_due,
    state::{NO_MEMORY, Returned, State, abort_on_panic},
    tags,
    typed::{Argument, Value, drop_quietly},
};
use neoc_module::has_room_for_parts;

/// A Rust value that a script holds. A function returns one to give it away, and takes one to have it for
/// itself, after which the script's is gone. To only use what a script holds, a function takes a `&T` or `&mut T`.
///
/// ```
/// use luau_vm::{Object, Vm};
///
/// struct Basket(Vec<String>);
///
/// let mut vm = Vm::new()?;
/// vm.offer(c"basket", || Object::new(Basket(Vec::new())))?;
/// vm.offer(c"put", |basket: &mut Basket, fruit: &str| basket.0.push(fruit.to_owned()))?;
/// vm.offer(c"count", |basket: &Basket| basket.0.len())?;
/// vm.run(c"=example", br#"local mine = basket() put(mine, "pear") assert(count(mine) == 1)"#)?;
/// # Ok::<(), luau_vm::Error>(())
/// ```
///
/// Luau's collector drops a value some time after no script can reach it. It does not see how much memory the values
/// have. A program with the [`CountingAllocator`](crate::CountingAllocator) has it collect
/// when the whole program holds much more than after the last time. Without that allocator, a script that makes many large
/// ones can use up all there is, and then the process ends.
///
/// A function that takes a value for itself has it alone: when it drops it, what the value owns is freed, such as
/// the buffer of a `Vec`. The place of the `T` itself stays until the collector comes, so box what is large there.
///
/// If several values panic when a function drops them, the script gets the first panic as its error. That is no longer
/// so for one that was taken [out of the object](Object::into_inner): if it panics while another panic unwinds, Rust ends the
/// process, as it does anywhere.
///
/// The `T` must be `'static`, because a script can keep it for as long as the VM is there. So it can have references to what is
/// always there, but not to what a call passes:
///
/// ```compile_fail
/// # let mut vm = luau_vm::Vm::new().unwrap();
/// fn iterate(text: &str) -> luau_vm::Object<std::str::Chars<'_>> {
///     luau_vm::Object::new(text.chars())
/// }
/// vm.offer(c"iterate", iterate);
/// ```
pub struct Object<T>(Option<T>);

impl<T> Object<T> {
    pub const fn new(value: T) -> Self {
        Self(Some(value))
    }

    /// Gives the value out. If it panics when dropped, `Object` no longer catches that while another panic unwinds.
    pub fn into_inner(mut self) -> T {
        self.0.take().expect("only this takes it")
    }
}

/// While one panic unwinds, Rust ends the process if another one leaves a destructor. A script could cause that with two
/// values that a function drops.
impl<T> Drop for Object<T> {
    fn drop(&mut self) {
        if mem::needs_drop::<T>() && thread::panicking() {
            drop_quietly(self.0.take());
        }
    }
}

/// What is in the userdata.
pub(crate) struct Stored {
    /// Of the `T`, or of the type that implements [`Slot`] itself. It is here so that asking for it needs no call.
    id: TypeId,
    /// An `Owned<T>`, or what `id` is of.
    value: ManuallyDrop<Box<dyn Slot>>,
}

/// The value, and who uses it.
pub struct Owned<T> {
    content: RefCell<Content<T>>,
    loops: Loops,
}

impl<T> Owned<T> {
    pub(crate) fn content(&self) -> &RefCell<Content<T>> {
        &self.content
    }

    pub(crate) fn loops(&self) -> &Loops {
        &self.loops
    }

    /// For when somebody uses the value already. If those are only loops, the function gets it, and they end.
    #[cold]
    fn end_loops_and_borrow(
        &self,
        function_name: &str,
    ) -> Result<RefMut<'_, Content<T>>, BorrowMutError> {
        self.loops.end_all(Some(function_name));
        self.content.try_borrow_mut()
    }
}

/// An [`Owned`] of any type, or what else a script holds as an object.
pub(crate) trait Slot {
    /// Nobody else can use the value while the result is there.
    fn taker(&self, function_name: String) -> Result<Box<dyn Taker + '_>, Cow<'static, str>>;

    fn loops(&self) -> &Loops;
}

/// Takes a value of any type out of an object.
pub trait Taker {
    fn take_boxed(&mut self) -> Box<dyn Any>;
}

/// A value that a function is about to take. Nobody else can use it.
pub struct HeldToTake<'a, T> {
    /// Always `Here` until [`HeldToTake::take`]: whoever makes this has checked it.
    content: RefMut<'a, Content<T>>,
    function_name: String,
}

impl<T> HeldToTake<'_, T> {
    /// To be called once.
    fn take(&mut self) -> T {
        let taken = Content::TakenBy(mem::take(&mut self.function_name));
        match mem::replace(&mut *self.content, taken) {
            Content::Here(value) => value,
            Content::TakenBy(_) => unreachable!("only what is there is held to be taken"),
        }
    }
}

impl<T: 'static> Slot for Owned<T> {
    fn taker(&self, function_name: String) -> Result<Box<dyn Taker + '_>, Cow<'static, str>> {
        let content = self.content.try_borrow_mut();
        let content = content.or_else(|_| self.end_loops_and_borrow(&function_name));
        taker_of(content, function_name, short_name::<T>)
    }

    fn loops(&self) -> &Loops {
        &self.loops
    }
}

/// For [`Slot::taker`], with the content as it could be borrowed, and what errors call its type.
pub(crate) fn taker_of<'a, T: 'static, N: Display>(
    content: Result<RefMut<'a, Content<T>>, BorrowMutError>,
    function_name: String,
    type_name: impl Fn() -> N,
) -> Result<Box<dyn Taker + 'a>, Cow<'static, str>> {
    let content = content.map_err(|_| about_used(&type_name))?;
    match &*content {
        Content::Here(_) => Ok(Box::new(HeldToTake {
            content,
            function_name,
        })),
        Content::TakenBy(earlier) => Err(about_taken(type_name, earlier)),
    }
}

impl<T: 'static> Taker for HeldToTake<'_, T> {
    fn take_boxed(&mut self) -> Box<dyn Any> {
        Box::new(self.take())
    }
}

/// The value of an object of any type, for a function that takes it, or `None` if it is something else.
pub(crate) fn hold_any<'state>(
    state: &State<'state>,
    argument: c_int,
) -> Option<Box<dyn Taker + 'state>> {
    let slot = &**state.stored(argument)?.value;
    // As in `collect_then_owned_or_refuse`. Here nothing says whether the type has something to drop.
    state.collect_if_due();
    if !has_room_for_parts() {
        state.raise(NO_MEMORY);
    }
    let taker = slot.taker(state.copy_of_function_name());
    Some(taker.unwrap_or_else(|problem| state.refuse(argument, &problem)))
}

/// Luau's collector drops these, and so does an error of Luau that unwinds. Neither could pass on a panic. What it
/// says is on stderr.
impl Drop for Stored {
    fn drop(&mut self) {
        // A loop can still be there: Luau drops objects in any order. No script can reach it any more, so nothing names a function.
        abort_on_panic(|| self.value.loops().end_all(None));
        // SAFETY: nobody uses the value after this.
        drop_quietly(unsafe { ManuallyDrop::take(&mut self.value) });
    }
}

/// Public, because the type of a public trait's member has it, but nobody can name it.
pub enum Content<T> {
    Here(T),
    /// The function that took it.
    TakenBy(String),
}

/// A type whose values scripts hold, for a [`Module`](crate::Module) with functions for it.
#[derive(Clone, Copy)]
pub struct ObjectType {
    id: fn() -> TypeId,
    name: fn() -> CString,
    /// Starts a loop over a value.
    start_loop: Option<lua_CFunction>,
    needs_integer_types: bool,
}

impl ObjectType {
    pub const fn of<T: 'static>() -> Self {
        Self {
            id: TypeId::of::<T>,
            name: short_name_for_luau::<T>,
            start_loop: None,
            needs_integer_types: false,
        }
    }

    /// A type that scripts can also loop over, as in `for key, value in map do`. The closure makes what they get from each entry of
    /// Rust's iterator, which cannot be `nil`, because Luau ends a loop there.
    ///
    /// ```
    /// # use std::collections::BTreeMap;
    /// use luau_vm::ObjectType;
    ///
    /// const PRICES: ObjectType =
    ///     ObjectType::of_iterable::<BTreeMap<u32, f64>, _, _>(|(number, price)| (*number, *price));
    /// ```
    ///
    /// During a loop, functions can use the value as `&T`. One that takes it as `&mut T` or for itself ends the loop: the next step
    /// is an error that names the function.
    ///
    /// The type can go to a VM on another thread, so the closure cannot have captured what must stay on this one.
    pub const fn of_iterable<T, F, R>(give: F) -> Self
    where
        T: 'static,
        for<'a> &'a T: IntoIterator,
        F: for<'a> Fn(<&'a T as IntoIterator>::Item) -> R + Copy + Send + Sync + 'static,
        R: for<'call> Value<During<'call> = R> + 'static,
    {
        Self {
            start_loop: Some(start_function::<T, F, R>(give)),
            needs_integer_types: R::NEEDS_INTEGER_TYPES,
            ..Self::of::<T>()
        }
    }

    /// Two types with the same key, of which there are 2^64, would only mix up what scripts find in them: which
    /// one a function gets does not depend on it.
    fn key(self) -> *mut c_void {
        struct Bits(u64);
        impl Hasher for Bits {
            fn write(&mut self, bytes: &[u8]) {
                for &byte in bytes {
                    self.0 = self.0.rotate_left(8) ^ u64::from(byte);
                }
            }

            fn write_u64(&mut self, bits: u64) {
                self.0 ^= bits;
            }

            fn finish(&self) -> u64 {
                self.0
            }
        }

        let mut bits = Bits(0);
        (self.id)().hash(&mut bits);
        const { assert!(size_of::<usize>() == size_of::<u64>()) };
        ptr::without_provenance_mut(bits.finish() as usize)
    }
}

/// The name of a type without its path and type parameters: `Duration` for `core::time::Duration`. What has no path, such as `(String, u32)`, keeps all of its name.
#[cold]
pub(crate) fn short_name<T>() -> String {
    without_path(type_name::<T>())
}

/// The same as a text of C.
fn short_name_for_luau<T>() -> CString {
    // No name in Rust source has a zero.
    CString::new(short_name::<T>()).unwrap_or_default()
}

fn without_path(whole: &str) -> String {
    // A path can have such a group in front of it too, as in `<App as Shop>::open::Basket`.
    let mut groups = 0;
    let mut before = ' ';
    let mut path = String::new();
    let mut characters = whole.chars();
    while let Some(character) = characters.next() {
        match character {
            '\'' if groups > 0 => skip_character(&mut characters),
            '<' => groups += 1,
            '>' if before != '-' => groups -= 1,
            _ if groups == 0 => path.push(character),
            _ => {}
        }
        before = character;
    }
    // As in `(..)`, `[..]`, `&..`, `*const ..`, `fn(..)` and `dyn ..`.
    if path.contains(['(', '[', '&', '*', ' ']) {
        return whole.to_owned();
    }
    path.rsplit_once("::")
        .map_or(path.as_str(), |(_, name)| name)
        .to_owned()
}

/// Skips what is behind the first `'` of a character among the parameters of a type, as in `Delimiter<'>'>`. It can also be
/// `'\''` or `'\u{..}'`. The `'` of a lifetime, as in `App<'_>`, has no other to end it.
fn skip_character(characters: &mut Chars<'_>) {
    let mut rest = characters.clone();
    if rest.next() == Some('\\') {
        rest.next();
        rest.find(|&end| end == '\'');
    } else if rest.next() != Some('\'') {
        return;
    }
    *characters = rest;
}

/// Makes objects possible in a new VM.
///
/// # Safety
/// `l` must be alive.
pub(crate) unsafe fn prepare(l: *mut lua_State) {
    unsafe extern "C-unwind" fn drop_object(_: *mut lua_State, data: *mut c_void) {
        // SAFETY: only `push` makes userdata with this tag, and Luau calls this once for each, as the last one that
        // uses it.
        drop(unsafe { data.cast::<Stored>().read() });
    }

    // SAFETY: as above.
    unsafe { lua_setuserdatadtor(l, tags::userdata::OBJECT, Some(drop_object)) };
}

/// # Safety
/// `l` must be running a call in a VM that is prepared, with room for a few values.
pub(crate) unsafe fn push<T: 'static>(l: *mut lua_State, value: T) {
    let value = Owned {
        content: RefCell::new(Content::Here(value)),
        loops: Loops::default(),
    };
    // SAFETY: as above.
    unsafe {
        push_userdata(l, TypeId::of::<T>(), Box::new(value));
        push_metatable(l, ObjectType::of::<T>());
        lua_setmetatable(l, -2);
    }
}

/// Pushes a new object, which still needs its metatable. If there is no memory for it, this raises an error and drops the value.
///
/// # Safety
/// `l` must be running a call in a VM that is prepared, with room for a few values. `id` must be what whoever reads the object expects for the
/// type of `value`.
pub(crate) unsafe fn push_userdata(l: *mut lua_State, id: TypeId, value: Box<dyn Slot>) {
    let value = Stored {
        id,
        value: ManuallyDrop::new(value),
    };
    // SAFETY: as above. The value is not Luau's yet, so the collector cannot drop it.
    unsafe { collect_if_due(l) };
    // SAFETY: as above. Luau aligns the memory for any type of C. If there is none, this raises, and drops the
    // value. Nothing can raise between getting the memory and filling it.
    unsafe {
        lua_newuserdatatagged(l, size_of::<Stored>(), tags::userdata::OBJECT)
            .cast::<Stored>()
            .write(value);
    }
}

/// Pushes the metatable that all objects of the type have.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
unsafe fn push_metatable(l: *mut lua_State, of: ObjectType) {
    let key = of.key();
    // SAFETY: as above. Only this file uses keys with this tag, and only for tables.
    unsafe {
        if lua_rawgetptagged(l, LUA_REGISTRYINDEX, key, tags::light::TYPE_KEY) != LUA_TNIL {
            return;
        }
        lua_settop(l, -2);
        // The other two are `__index` and `__iter`.
        lua_createtable(l, 0, 3);
        // What `typeof` gives. Luau copies it.
        lua_pushstring(l, (of.name)().as_ptr());
        lua_setfield(l, -2, c"__type".as_ptr());
        lua_setreadonly(l, -1, 1);
        lua_pushvalue(l, -1);
        lua_rawsetptagged(l, LUA_REGISTRYINDEX, key, tags::light::TYPE_KEY);
    }
}

/// Pushes the metatable of the type, for [`set_methods`], and notes it for [`forget_methods`]. All that can run out of
/// memory is done here, so that `set_methods` needs none.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
pub(crate) unsafe fn push_prepared_metatable(l: *mut lua_State, of: ObjectType) {
    // SAFETY: as above.
    unsafe {
        push_metatable(l, of);
        if lua_rawgetptagged(
            l,
            LUA_REGISTRYINDEX,
            ptr::null_mut(),
            tags::light::METHODS_KEY,
        ) == LUA_TNIL
        {
            lua_settop(l, -2);
            lua_createtable(l, 0, 0);
            lua_pushvalue(l, -1);
            lua_rawsetptagged(
                l,
                LUA_REGISTRYINDEX,
                ptr::null_mut(),
                tags::light::METHODS_KEY,
            );
        }
        // The metatable is also a key, so that the list has it once.
        lua_pushvalue(l, -2);
        if lua_rawget(l, -2) == LUA_TNIL {
            lua_pushvalue(l, -3);
            lua_rawseti(l, -3, lua_objlen(l, -3) + 1);
            lua_pushvalue(l, -3);
            lua_pushboolean(l, 1);
            lua_rawset(l, -4);
        }
        lua_settop(l, -3);
    }
}

/// Takes the methods and the loops away from all types, since a script must not find what an earlier one asked for.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
pub(crate) unsafe fn forget_methods(l: *mut lua_State) {
    // SAFETY: as above. Only `push_prepared_metatable` uses the key, for a list of metatables.
    unsafe {
        if lua_rawgetptagged(
            l,
            LUA_REGISTRYINDEX,
            ptr::null_mut(),
            tags::light::METHODS_KEY,
        ) != LUA_TNIL
        {
            for place in 1..=lua_objlen(l, -1) {
                lua_rawgeti(l, -1, place);
                lua_pushnil(l);
                lua_pushboolean(l, 0);
                set_methods(l);
                lua_settop(l, -2);
            }
            lua_pushnil(l);
            lua_rawsetptagged(
                l,
                LUA_REGISTRYINDEX,
                ptr::null_mut(),
                tags::light::METHODS_KEY,
            );
        }
        lua_settop(l, -2);
    }
}

/// Pushes the function that starts a loop over a value of the type, for [`set_methods`], or `false` if scripts cannot loop over one.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values.
pub(crate) unsafe fn push_loop(l: *mut lua_State, of: ObjectType) {
    // SAFETY: as above.
    unsafe {
        let Some(start_loop) = of.start_loop else {
            lua_pushboolean(l, 0);
            return;
        };
        if of.needs_integer_types {
            add_types(l);
        }
        // The name for `State::function_name`.
        lua_pushstring(l, c"for".as_ptr());
        lua_pushcclosurek(l, Some(start_loop), c"__iter".as_ptr(), 1, None);
    }
}

/// Takes two values off the stack, and gives them to a type until [`forget_methods`]: a table, so that scripts can write `value:name()` for
/// its functions, and on top of it what [`push_loop`] pushed. With `nil` and `false` there are no methods and no loops. Raises no error,
/// because the metatable has room for both fields, whose names Luau keeps.
/// That holds however often it is called, since in a table of this size no two of the three names begin their search at the same place
/// (`luaS_hash & 3`). Otherwise a field that was removed and collected could make Luau grow the table. Check it when you update Luau.
///
/// # Safety
/// `l` must be running a protected call, with room for a value. On its stack must be a metatable from
/// [`push_prepared_metatable`], and the two values on top of it.
pub(crate) unsafe fn set_methods(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        lua_setreadonly(l, -3, 0);
        if lua_type(l, -1) == LUA_TBOOLEAN {
            lua_settop(l, -2);
            lua_pushnil(l);
        }
        lua_setfield(l, -3, c"__iter".as_ptr());
        lua_setfield(l, -2, c"__index".as_ptr());
        lua_setreadonly(l, -1, 1);
    }
}

/// What a script passed, if it is an object of any type.
///
/// # Safety
/// `l` must be running a call, the index must be one that Luau allows, and what is there must stay there for as
/// long as the result is in use.
#[inline]
pub(crate) unsafe fn stored<'a>(l: *mut lua_State, argument: c_int) -> Option<&'a Stored> {
    // SAFETY: as above. Only `push` makes userdata with this tag. Luau never moves it, and keeps it as long as it
    // is on the stack.
    unsafe {
        lua_touserdatatagged(l, argument, tags::userdata::OBJECT)
            .cast::<Stored>()
            .as_ref()
    }
}

/// As [`stored`], but only an object of this type.
///
/// # Safety
/// `l` must be running a call, the index must be one that Luau allows, and what is there must stay there for as
/// long as the result is in use.
#[inline]
pub(crate) unsafe fn owned<'a, T: 'static>(
    l: *mut lua_State,
    argument: c_int,
) -> Option<&'a Owned<T>> {
    // SAFETY: as above.
    let stored = unsafe { stored(l, argument) }?;
    // SAFETY: `push` only stores this type beside its `id`.
    unsafe { stored.slot(TypeId::of::<T>()) }
}

impl Stored {
    /// What is stored, if it was stored with this `id`.
    ///
    /// # Safety
    /// What was stored with this `id` must be an `S`.
    #[inline]
    pub(crate) unsafe fn slot<S: Slot>(&self, id: TypeId) -> Option<&S> {
        if self.id != id {
            return None;
        }
        let value: *const dyn Slot = &**self.value;
        // SAFETY: as above.
        Some(unsafe { &*value.cast::<S>() })
    }
}

/// Has Luau collect first, if that is due.
fn collect_then_owned_or_refuse<'call, T: 'static>(
    state: &State<'call>,
    argument: c_int,
) -> &'call Owned<T> {
    // The calls before this one can have made objects larger, but not those that have nothing to drop.
    if mem::needs_drop::<T>() {
        state.collect_if_due();
    }
    state
        .object(argument)
        .unwrap_or_else(|| state.refuse_type(argument, &short_name_for_luau::<T>()))
}

/// The value cannot be taken while the result is there, nor changed. That ends with the call.
#[inline]
pub(crate) fn borrow_shared<'call, T: 'static>(
    state: &State<'call>,
    argument: c_int,
) -> Ref<'call, T> {
    let Ok(content) = collect_then_owned_or_refuse::<T>(state, argument)
        .content
        .try_borrow()
    else {
        refuse_used::<T>(state, argument)
    };
    Ref::filter_map(content, |content| match content {
        Content::Here(value) => Some(value),
        Content::TakenBy(_) => None,
    })
    .unwrap_or_else(|content| refuse_taken(state, argument, &content))
}

/// Ends the loops over a value that the running function is to change or take. Raises an error if there is no memory for the name of
/// the function, which the loops keep.
#[cold]
pub(crate) fn end_loops_of(state: &State<'_>, loops: &Loops) {
    if !has_room_for_parts() {
        state.raise(NO_MEMORY);
    }
    loops.end_all(Some(&state.function_name()));
}

#[cold]
fn end_loops_and_borrow<'call, T>(
    state: &State<'_>,
    owned: &'call Owned<T>,
) -> Result<RefMut<'call, Content<T>>, BorrowMutError> {
    end_loops_of(state, &owned.loops);
    owned.content.try_borrow_mut()
}

/// As [`borrow_shared`], but nobody else can use the value at all, and loops over it end. The result is always `Here`, because a value that is gone
/// raises an error. The caller asks for it again, which is 3 instructions a call less than `RefMut::filter_map`.
///
/// `Slot::taker` does the same with an error as its result. To share that costs each call of a method 3 instructions.
#[inline]
fn borrow_exclusively<'call, T: 'static>(
    state: &State<'call>,
    argument: c_int,
) -> RefMut<'call, Content<T>> {
    let owned = collect_then_owned_or_refuse::<T>(state, argument);
    let content = owned.content.try_borrow_mut();
    let Ok(content) = content.or_else(|_| end_loops_and_borrow(state, owned)) else {
        refuse_used::<T>(state, argument)
    };
    if matches!(*content, Content::TakenBy(_)) {
        refuse_taken(state, argument, &content)
    }
    content
}

#[cold]
fn refuse_used<T>(state: &State<'_>, argument: c_int) -> ! {
    state.refuse(argument, about_used(short_name::<T>))
}

/// The name of the type is only asked for if there is memory for the text.
pub(crate) fn about_used<N: Display>(type_name: impl FnOnce() -> N) -> Cow<'static, str> {
    if !has_room_for_parts() {
        return NO_MEMORY.into();
    }
    format!("this call uses the {} already", type_name()).into()
}

pub(crate) fn about_taken<N: Display>(
    type_name: impl FnOnce() -> N,
    function: &str,
) -> Cow<'static, str> {
    if !has_room_for_parts() {
        return NO_MEMORY.into();
    }
    format!("the {} is gone, '{function}' took it", type_name()).into()
}

#[cold]
fn refuse_taken<T>(state: &State<'_>, argument: c_int, content: &Content<T>) -> ! {
    let Content::TakenBy(function) = content else {
        unreachable!("only for a value that is gone")
    };
    state.refuse(argument, about_taken(short_name::<T>, function))
}

impl<T: 'static> Argument for &T {
    type During<'call> = &'call T;
    type Held<'state> = Ref<'state, T>;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.object::<T>(argument).is_some()
    }

    #[inline]
    fn hold<'state>(state: &State<'state>, argument: c_int) -> Ref<'state, T> {
        borrow_shared(state, argument)
    }

    #[inline]
    fn lend<'call>(held: &'call mut Ref<'_, T>) -> &'call T {
        held
    }
}

impl<T: 'static> Argument for &mut T {
    type During<'call> = &'call mut T;
    type Held<'state> = RefMut<'state, T>;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.object::<T>(argument).is_some()
    }

    #[inline]
    fn hold<'state>(state: &State<'state>, argument: c_int) -> RefMut<'state, T> {
        RefMut::map(
            borrow_exclusively(state, argument),
            |content| match content {
                Content::Here(value) => value,
                Content::TakenBy(_) => unreachable!("`borrow_exclusively` refuses it"),
            },
        )
    }

    #[inline]
    fn lend<'call>(held: &'call mut RefMut<'_, T>) -> &'call mut T {
        held
    }
}

impl<T: 'static> Argument for Object<T> {
    type During<'call> = Self;
    type Held<'state> = HeldToTake<'state, T>;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.object::<T>(argument).is_some()
    }

    fn hold<'state>(state: &State<'state>, argument: c_int) -> Self::Held<'state> {
        HeldToTake {
            content: borrow_exclusively(state, argument),
            function_name: state.copy_of_function_name(),
        }
    }

    /// Only now it is taken: every other argument is a right one too.
    fn lend(held: &mut Self::Held<'_>) -> Self {
        Self::new(held.take())
    }
}

impl<T: 'static> Value for Object<T> {
    type During<'call> = Self;

    #[inline]
    fn give(value: Self, state: State<'_>) -> Returned<'_> {
        state.return_object(value.into_inner())
    }
}
