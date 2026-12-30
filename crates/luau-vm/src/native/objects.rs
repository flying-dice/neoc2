//! The objects of native modules: values that stay in the memory of their library. Scripts hold them as userdata, the same way as the
//! [objects](crate::Object) of this program, so that `neoc` checks each use and frees each value once. The library cannot see the handle.

use std::{
    alloc::{Layout, dealloc},
    any::{Any, TypeId},
    borrow::Cow,
    cell::{Cell, Ref, RefCell, RefMut},
    ffi::{c_int, c_void},
    mem,
    ptr::{self, NonNull},
    rc::Rc,
};

use luau_sys::*;
use neoc_module::interface::{
    MAX_PARAMETERS, Payload, flag, kind,
    v2::{Function, Library, ObjectType, Value},
};

use super::{
    Arguments, Callee, c_text, called_function, give as give_value, give_or_raise, refuse_result,
    set_functions, utf8,
};
use crate::{
    loops::{Loops, Progress, about_ended, begin},
    object::{self, Content, Slot, Taker, about_taken, about_used, end_loops_of},
    state::{self, State, c_function},
    tags,
    typed::{catch_or_raise, drop_quietly},
};

/// What [`State::data`](State) has for a function of a library with objects, after the function: the library.
pub(super) const LIBRARY_DATA: c_int = 1;

/// The kinds that a parameter with an object can have.
pub(super) fn is_object_argument(kind: u32) -> bool {
    matches!(
        kind,
        kind::OBJECT | kind::OBJECT_TO_CHANGE | kind::OBJECT_TO_TAKE
    )
}

/// The kinds that a result with an object can have.
pub(super) fn is_object_result(kind: u32) -> bool {
    matches!(kind, kind::OBJECT | kind::OPTIONAL_OBJECT)
}

/// The kinds of parameters that the call keeps something for. An `ANYTHING` can be an object, but names no type, so it is not among
/// [those with one](is_object_argument).
pub(super) fn is_held(kind: u32) -> bool {
    is_object_argument(kind) || kind == kind::ANYTHING
}

/// Whether a value of this kind names a type.
pub(super) fn has_type(kind: u32) -> bool {
    is_object_argument(kind) || is_object_result(kind)
}

/// Whether the type is the iterator of a loop. `Check` refuses one that has other methods beside the one for the next entry.
///
/// # Safety
/// The type must come from a library as the interface says.
pub(super) unsafe fn is_iterator(of: &'static ObjectType) -> bool {
    // SAFETY: as above.
    matches!(unsafe { of.methods.items() }, [method] if method.flags & flag::NEXT != 0)
}

/// A value in a library. Dropping this frees it.
struct NativeValue {
    pointer: NonNull<c_void>,
    free: unsafe extern "C" fn(*mut c_void),
}

impl NativeValue {
    /// The function that takes the value frees it.
    fn give_away(self) {
        mem::forget(self);
    }
}

impl Drop for NativeValue {
    fn drop(&mut self) {
        // SAFETY: the library has returned the pointer as an object of the type that `free` is of, nothing uses it any more, and this is
        // the only call. It is on the thread of the VM, which `Vm` cannot leave.
        unsafe { (self.free)(self.pointer.as_ptr()) };
    }
}

/// What a script holds.
struct NativeObject {
    of: &'static ObjectType,
    content: RefCell<Content<NativeValue>>,
    loops: Loops,
}

impl Slot for NativeObject {
    fn taker(&self, function_name: String) -> Result<Box<dyn Taker + '_>, Cow<'static, str>> {
        let content = self.content.try_borrow_mut();
        let content = content.or_else(|_| {
            self.loops.end_all(Some(&function_name));
            self.content.try_borrow_mut()
        });
        object::taker_of(content, function_name, || type_name(self.of))
    }

    fn loops(&self) -> &Loops {
        &self.loops
    }
}

fn type_name(of: &'static ObjectType) -> &'static str {
    // SAFETY: `Check` has found that it is a text of UTF-8, which is there forever.
    unsafe { utf8(&of.name) }
}

/// Where Luau's registry has the metatable of the type. A type is the same only within one library, so its address says which one it is.
fn key(of: &'static ObjectType) -> *mut c_void {
    ptr::from_ref(of).cast_mut().cast()
}

/// Makes the metatable that all objects of each type have in this VM, if it is not there yet. So a result needs nothing but the memory for
/// its handle.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values, and `library` must have passed `Check`.
pub(super) unsafe fn prepare_types(l: *mut lua_State, library: &'static Library) {
    // SAFETY: as above. Only this file uses keys with this tag, and only for tables. Luau copies the names.
    unsafe {
        for of in library.types.items() {
            let is_new =
                lua_rawgetptagged(l, LUA_REGISTRYINDEX, key(of), tags::light::NATIVE_TYPE_KEY)
                    == LUA_TNIL;
            lua_settop(l, -2);
            if !is_new {
                continue;
            }
            lua_createtable(l, 0, 3);
            lua_pushstring(l, c_text(&of.name).as_ptr());
            lua_setfield(l, -2, c"__type".as_ptr());
            let methods = of.methods.items();
            lua_createtable(l, 0, methods.len().try_into().unwrap_or(0));
            set_functions(l, methods, Some(ptr::from_ref(library).cast()));
            lua_setreadonly(l, -1, 1);
            lua_setfield(l, -2, c"__index".as_ptr());
            if let Some(start) = methods
                .iter()
                .find(|method| method.flags & flag::STARTS_LOOP != 0)
            {
                push_loop(l, library, start);
                lua_setfield(l, -2, c"__iter".as_ptr());
            }
            lua_setreadonly(l, -1, 1);
            lua_rawsetptagged(l, LUA_REGISTRYINDEX, key(of), tags::light::NATIVE_TYPE_KEY);
        }
    }
}

/// Pushes `__iter` of a type, for a method that starts a loop. It finds the method and the library as a method that scripts call does.
///
/// # Safety
/// As for [`prepare_types`], with a method of a type of the library.
unsafe fn push_loop(l: *mut lua_State, library: &'static Library, method: &'static Function) {
    // SAFETY: as above.
    unsafe {
        // The name for `State::function_name`.
        lua_pushstring(l, c"for".as_ptr());
        for pointer in [
            ptr::from_ref(method).cast::<c_void>(),
            ptr::from_ref(library).cast(),
        ] {
            lua_pushlightuserdatatagged(l, pointer.cast_mut(), 0);
        }
        let start = c_function(start_loop).call;
        lua_pushcclosurek(l, Some(start), c"__iter".as_ptr(), 3, None);
    }
}

/// A loop over an object, which its function for each step has.
struct NativeLoop {
    progress: Rc<RefCell<Progress<Running>>>,
    /// Of the object.
    of: &'static ObjectType,
    /// The method of the iterator.
    next: &'static Function,
    /// Those of the library, for entries that are objects.
    types: &'static [ObjectType],
}

/// Rust drops these in this order: the iterator is freed while nothing can change the object that it points into.
struct Running {
    iterator: NativeValue,
    _borrow: Ref<'static, Content<NativeValue>>,
}

fn start_loop(state: State<'_>) -> state::Returned<'_> {
    let method: &'static Function = called_function(&state);
    let types = Function::types(&state);
    // SAFETY: the library is there forever, and `Check` has found that the method takes its object, of a type that is there.
    let of = &types[unsafe { method.parameters.items() }[0].object as usize];
    // As `call` does: before the borrow, so that a collection finds no object in use by this call.
    state.collect_if_due();
    let object = object_of_type(&state, 1, of);
    let Ok(borrow) = object.content.try_borrow() else {
        state.refuse(1, about_used(|| type_name(of)))
    };
    let pointer = pointer_of(&state, 1, of, &borrow);
    // SAFETY: only the lifetime changes. Nothing uses the object or the `Ref` after it has ended: `Stored` ends all loops in the list
    // before it drops the object, which stays in its place until then. The loop is in the list as soon as there is one. If something
    // fails before that, the `Ref` goes while the script's argument still keeps the object.
    let borrow = unsafe {
        mem::transmute::<Ref<'_, Content<NativeValue>>, Ref<'static, Content<NativeValue>>>(borrow)
    };
    let answer = Arguments::of_object(pointer).pass_to(method);
    if answer.returned.kind != kind::OBJECT {
        // An error, a panic or a wrong kind, all of which this raises.
        // SAFETY: the method has returned this, and it is there until `answer` is dropped.
        return unsafe {
            give_or_raise::<Function, Held<'_>>(state, method, &answer.returned, |_| types)
        };
    }
    // SAFETY: the kind says which field it is.
    let Some(pointer) = NonNull::new(unsafe { answer.returned.payload.object }) else {
        refuse_result(&state)
    };
    let iterator_type = &types[method.result.object as usize];
    // Declared after `borrow`, so it is freed first if anything fails.
    let iterator = NativeValue {
        pointer,
        free: iterator_type.free,
    };
    drop(answer);
    // SAFETY: as above. `Check` has found that the iterator's type has one method, the one for the next entry.
    let next = &unsafe { iterator_type.methods.items() }[0];
    let running = Running {
        iterator,
        _borrow: borrow,
    };
    let progress = catch_or_raise(&state, || begin(&object.loops, running));
    let kept = NativeLoop {
        progress,
        of,
        next,
        types,
    };
    state.return_step(c_function(step).call, kept)
}

fn step(state: State<'_>) -> state::Returned<'_> {
    let content = state.kept_for_step::<NativeLoop>().content().borrow();
    let Content::Here(this) = &*content else {
        unreachable!("no function takes it")
    };
    // Held until the entry is copied, so that nothing can free the iterator that it can point into.
    let mut progress = this.progress.borrow_mut();
    match &mut *progress {
        Progress::Runs(running) => {
            let answer = Arguments::of_object(running.iterator.pointer.as_ptr()).pass_to(this.next);
            if answer.returned.kind == kind::NOTHING {
                // It can point into the iterator, which this frees.
                drop(answer);
                *progress = Progress::Finished;
                return state.return_nil();
            }
            // SAFETY: the method has returned this, and it is there until `answer` is dropped.
            unsafe {
                give_or_raise::<Function, Held<'_>>(state, this.next, &answer.returned, |_| {
                    this.types
                })
            }
        }
        Progress::Finished => state.return_nil(),
        Progress::EndedBy(function) => state.raise(about_ended(function, type_name(this.of))),
    }
}

/// The handle for an object that a function has returned.
pub(super) fn give<'call>(
    state: State<'call>,
    of: &'static ObjectType,
    pointer: *mut c_void,
) -> state::Returned<'call> {
    let Some(pointer) = NonNull::new(pointer) else {
        refuse_result(&state)
    };
    // From here on it is freed if anything fails.
    let value = NativeValue {
        pointer,
        free: of.free,
    };
    give_handle(state, of, value)
}

/// Gives each of several results of a function with objects. All objects among them are `neoc`'s from here on, also if one
/// of the values raises an error.
///
/// # Safety
/// As for `give_several`, with a listed result, and `types` must be those of the library of the function.
#[inline(never)]
pub(super) unsafe fn give_several<'call, F: Callee>(
    state: State<'call>,
    function: &'static F,
    types: &'static [ObjectType],
    values: *const Payload,
) -> state::Returned<'call> {
    if values.is_null() {
        refuse_result(&state)
    }
    // SAFETY: the call is running.
    let listed = || unsafe { function.listed() }.enumerate();
    // Taken before anything can raise an error, which then frees those that have no handle yet.
    let owned: [Cell<Option<NativeValue>>; kind::MOST_RESULTS] = Default::default();
    for (place, value) in listed() {
        if is_object_result(value.kind) {
            // SAFETY: there is a value for each item, and its kind says which field it is.
            let pointer = unsafe { (*values.add(place)).object };
            let free = types[value.object as usize].free;
            owned[place].set(NonNull::new(pointer).map(|pointer| NativeValue { pointer, free }));
        }
    }
    // SAFETY: the call is running.
    unsafe { luaL_checkstack(state.as_raw(), LUA_MINSTACK, c"results".as_ptr()) };
    state.return_each(listed(), |state, (place, value)| {
        if !is_object_result(value.kind) {
            // SAFETY: as above.
            return unsafe { give_value(state, function, value.kind, &*values.add(place)) };
        }
        match owned[place].take() {
            Some(object) => give_handle(state, &types[value.object as usize], object),
            None if value.kind == kind::OPTIONAL_OBJECT => state.return_nil(),
            None => refuse_result(&state),
        }
    })
}

/// The handle for a value, which frees it from here on.
fn give_handle<'call>(
    state: State<'call>,
    of: &'static ObjectType,
    value: NativeValue,
) -> state::Returned<'call> {
    let object = NativeObject {
        of,
        content: RefCell::new(Content::Here(value)),
        loops: Loops::default(),
    };
    // SAFETY: the call is running, in a VM that is prepared for objects, and has room for these two values. The module has made the
    // metatable when it was loaded, and `native_object` reads what has this id as a `NativeObject`.
    unsafe {
        state.return_pushed(|l| {
            object::push_userdata(l, TypeId::of::<NativeObject>(), Box::new(object));
            lua_rawgetptagged(l, LUA_REGISTRYINDEX, key(of), tags::light::NATIVE_TYPE_KEY);
            lua_setmetatable(l, -2);
            1
        })
    }
}

/// Nothing if it is something else.
fn native_object<'call>(state: &State<'call>, argument: c_int) -> Option<&'call NativeObject> {
    // SAFETY: only `give` stores with this id, and it stores this type.
    unsafe { state.stored(argument)?.slot(TypeId::of::<NativeObject>()) }
}

/// Raises an error in the script if the argument is not an object of this type.
fn object_of_type<'call>(
    state: &State<'call>,
    argument: c_int,
    of: &'static ObjectType,
) -> &'call NativeObject {
    let object = native_object(state, argument).filter(|object| ptr::eq(object.of, of));
    let Some(object) = object else {
        // SAFETY: `Check` has passed the name.
        state.refuse_type(argument, &unsafe { c_text(&of.name) })
    };
    object
}

/// Raises an error in the script if the object is gone.
fn pointer_of(
    state: &State<'_>,
    argument: c_int,
    of: &'static ObjectType,
    content: &Content<NativeValue>,
) -> *mut c_void {
    match content {
        Content::Here(value) => value.pointer.as_ptr(),
        Content::TakenBy(function) => {
            state.refuse(argument, about_taken(|| type_name(of), function))
        }
    }
}

/// What keeps the objects of one call, from when they are read until the result, which can point into them, is copied.
pub(super) trait Objects<'call>: Default {
    /// Without it, a call does not look for objects.
    const CAN_HOLD: bool;

    /// Raises an error in the script if the argument is not an object that the function can have like this.
    fn read(
        &mut self,
        state: &State<'call>,
        argument: c_int,
        value: Value,
        types: &'static [ObjectType],
    ) -> Payload;

    /// Marks what the function takes as gone. To be called once all arguments are read, and then the function must be called.
    fn take(&mut self, state: &State<'call>);
}

/// Says what a call keeps its objects in, however long it is.
pub(super) trait Holding {
    type During<'call>: Objects<'call>;
}

impl Holding for () {
    type During<'call> = ();
}

impl Holding for Held<'static> {
    type During<'call> = Held<'call>;
}

/// For a function without objects.
impl<'call> Objects<'call> for () {
    const CAN_HOLD: bool = false;

    fn read(&mut self, _: &State<'call>, _: c_int, _: Value, _: &'static [ObjectType]) -> Payload {
        unreachable!("this function has no objects")
    }

    fn take(&mut self, _: &State<'call>) {}
}

/// How one argument uses its object. The borrows stop another argument of the same call from using it in a way that Rust forbids.
enum Use<'call> {
    Read {
        _borrow: Ref<'call, Content<NativeValue>>,
    },
    Change {
        _borrow: RefMut<'call, Content<NativeValue>>,
    },
    Take(RefMut<'call, Content<NativeValue>>),
    /// An object of any sort that an `ANYTHING` is about to take, with what the library writes into. That has its own place, because
    /// this moves once it is read.
    TakeAnything {
        taker: Box<dyn Taker + 'call>,
        is_dropped: Rc<Cell<u32>>,
    },
    /// It was taken.
    Anything {
        _value: Taken,
    },
}

/// A value that an `ANYTHING` has taken. Dropping this, once the function has returned, frees it if the library has dropped it, and
/// leaks it otherwise, as `std::mem::forget` in the library means it.
struct Taken {
    /// Always `Some` until this is dropped.
    value: Option<Box<dyn Any>>,
    is_dropped: Rc<Cell<u32>>,
}

impl Drop for Taken {
    fn drop(&mut self) {
        let Some(value) = self.value.take() else {
            return;
        };
        if self.is_dropped.get() == 1 {
            // A panic of the value cannot reach the script any more.
            drop_quietly(value);
        } else {
            forget_boxed(value);
        }
    }
}

/// As `std::mem::forget` of the value itself: the box that `take_boxed` has put around it is freed, and only what the value owns is
/// leaked.
fn forget_boxed(value: Box<dyn Any>) {
    let layout = Layout::for_value(&*value);
    let value = Box::into_raw(value).cast::<u8>();
    if layout.size() != 0 {
        // SAFETY: a `Box` has this memory from the global allocator with this layout. Nothing uses the value in it any more.
        unsafe { dealloc(value, layout) };
    }
}

#[derive(Default)]
pub(super) struct Held<'call> {
    /// By the place of the argument.
    uses: [Option<Use<'call>>; MAX_PARAMETERS],
    takes_any: bool,
}

impl<'call> Objects<'call> for Held<'call> {
    const CAN_HOLD: bool = true;

    fn read(
        &mut self,
        state: &State<'call>,
        argument: c_int,
        value: Value,
        types: &'static [ObjectType],
    ) -> Payload {
        if value.kind == kind::ANYTHING {
            return self.read_anything(state, argument);
        }
        let of = &types[value.object as usize];
        let object = object_of_type(state, argument, of);
        let refuse_used = || state.refuse(argument, about_used(|| type_name(of)));
        let pointer_of = |content: &Content<NativeValue>| pointer_of(state, argument, of, content);
        let (used, pointer) = if value.kind == kind::OBJECT {
            let Ok(borrow) = object.content.try_borrow() else {
                refuse_used()
            };
            let pointer = pointer_of(&borrow);
            (Use::Read { _borrow: borrow }, pointer)
        } else {
            let borrow = object.content.try_borrow_mut().or_else(|_| {
                // If only loops use it, they end.
                end_loops_of(state, &object.loops);
                object.content.try_borrow_mut()
            });
            let Ok(borrow) = borrow else { refuse_used() };
            let pointer = pointer_of(&borrow);
            let used = if value.kind == kind::OBJECT_TO_TAKE {
                self.takes_any = true;
                Use::Take(borrow)
            } else {
                Use::Change { _borrow: borrow }
            };
            (used, pointer)
        };
        // Arguments count from 1.
        self.uses[argument as usize - 1] = Some(used);
        Payload { object: pointer }
    }

    fn take(&mut self, state: &State<'call>) {
        if !self.takes_any {
            return;
        }
        // All that can fail comes first: once one object is marked as gone, nothing may stop the call.
        let names = self
            .uses
            .each_ref()
            .map(|used| matches!(used, Some(Use::Take(_))).then(|| state.copy_of_function_name()));
        for (used, name) in self.uses.iter_mut().zip(names) {
            match (used.take(), name) {
                (Some(Use::Take(mut content)), Some(name)) => {
                    if let Content::Here(value) =
                        mem::replace(&mut *content, Content::TakenBy(name))
                    {
                        value.give_away();
                    }
                    *used = Some(Use::Take(content));
                }
                // It has its copy of the name already.
                (
                    Some(Use::TakeAnything {
                        mut taker,
                        is_dropped,
                    }),
                    _,
                ) => {
                    let _value = Taken {
                        value: Some(taker.take_boxed()),
                        is_dropped,
                    };
                    *used = Some(Use::Anything { _value });
                }
                (other, _) => *used = other,
            }
        }
    }
}

impl<'call> Held<'call> {
    /// Null if the argument is no object. Raises an error in the script if it is missing, or an object that is gone or in use.
    fn read_anything(&mut self, state: &State<'call>, argument: c_int) -> Payload {
        state.check_any(argument);
        let Some(taker) = object::hold_any(state, argument) else {
            return Payload {
                is_dropped: ptr::null_mut(),
            };
        };
        self.takes_any = true;
        let is_dropped = Rc::new(Cell::new(0));
        let payload = Payload {
            is_dropped: is_dropped.as_ptr(),
        };
        // Arguments count from 1.
        self.uses[argument as usize - 1] = Some(Use::TakeAnything { taker, is_dropped });
        payload
    }
}
