//! The objects of native modules: values that stay in the memory of their library. Scripts hold them as userdata, the same way as the
//! [objects](crate::Object) of this program, so that `neoc` checks each use and frees each value once. The library cannot see the handle.

use std::{
    any::TypeId,
    borrow::Cow,
    cell::{Ref, RefCell, RefMut},
    ffi::{c_int, c_void},
    mem,
    ptr::{self, NonNull},
};

use luau_sys::*;
use neoc_module::interface::{
    MAX_PARAMETERS, Payload, kind,
    v2::{Library, ObjectType, Value},
};

use super::{c_text, refuse_result, set_functions, utf8};
use crate::{
    loops::Loops,
    object::{self, Content, Slot, Taker, about_taken, about_used},
    state::{self, State},
    tags,
};

/// What [`State::data`](State) has for a function of a library with objects, after the function: the library.
pub(super) const LIBRARY_DATA: c_int = 1;

pub(super) fn is_object_kind(kind: u32) -> bool {
    matches!(
        kind,
        kind::OBJECT | kind::OBJECT_TO_CHANGE | kind::OBJECT_TO_TAKE
    )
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
    /// None yet: scripts cannot loop over these.
    loops: Loops,
}

impl Slot for NativeObject {
    fn taker(&self, function_name: String) -> Result<Box<dyn Taker + '_>, Cow<'static, str>> {
        let content = self.content.try_borrow_mut();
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
            lua_createtable(l, 0, 2);
            lua_pushstring(l, c_text(&of.name).as_ptr());
            lua_setfield(l, -2, c"__type".as_ptr());
            let methods = of.methods.items();
            lua_createtable(l, 0, methods.len().try_into().unwrap_or(0));
            set_functions(l, methods, Some(ptr::from_ref(library).cast()));
            lua_setreadonly(l, -1, 1);
            lua_setfield(l, -2, c"__index".as_ptr());
            lua_setreadonly(l, -1, 1);
            lua_rawsetptagged(l, LUA_REGISTRYINDEX, key(of), tags::light::NATIVE_TYPE_KEY);
        }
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
    let object = NativeObject {
        of,
        content: RefCell::new(Content::Here(NativeValue {
            pointer,
            free: of.free,
        })),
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
        let of = &types[value.object as usize];
        let object = native_object(state, argument).filter(|object| ptr::eq(object.of, of));
        let Some(object) = object else {
            // SAFETY: `Check` has passed the name.
            state.refuse_type(argument, &unsafe { c_text(&of.name) })
        };
        let refuse_used = || state.refuse(argument, about_used(|| type_name(of)));
        let pointer_of = |content: &Content<NativeValue>| match content {
            Content::Here(value) => value.pointer.as_ptr(),
            Content::TakenBy(function) => {
                state.refuse(argument, about_taken(|| type_name(of), function))
            }
        };
        let (used, pointer) = if value.kind == kind::OBJECT {
            let Ok(borrow) = object.content.try_borrow() else {
                refuse_used()
            };
            let pointer = pointer_of(&borrow);
            (Use::Read { _borrow: borrow }, pointer)
        } else {
            let Ok(borrow) = object.content.try_borrow_mut() else {
                refuse_used()
            };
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
            let (Some(Use::Take(content)), Some(name)) = (used, name) else {
                continue;
            };
            if let Content::Here(value) = mem::replace(&mut **content, Content::TakenBy(name)) {
                value.give_away();
            }
        }
    }
}
