//! Objects of native modules that scripts hold, as userdata with the tag [`tags::NATIVE_OBJECT`]. Only this file makes those.
//! They behave as [`Object`](crate::Object) does, but only their library knows what is in them.

use std::{
    cell::{Ref, RefCell, RefMut},
    ffi::{c_int, c_void},
    ptr,
};

use luau_sys::*;
use neoc_module::interface::{ObjectType, kind};

use super::{c_text, push_functions, utf8};
use crate::{
    object::{Content, refuse_taken, refuse_used},
    state::State,
    tags,
};

/// What is in the userdata.
pub(crate) struct Stored {
    of: &'static ObjectType,
    object: RefCell<Content<*mut c_void>>,
}

/// Luau's collector drops these, and so does an error of Luau that unwinds.
impl Drop for Stored {
    fn drop(&mut self) {
        if let Content::Here(object) = *self.object.get_mut() {
            // SAFETY: the object is still ours, and nobody uses it after this.
            unsafe { (self.of.drop)(object) };
        }
    }
}

/// Makes objects of native modules possible in a new VM.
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
    unsafe { lua_setuserdatadtor(l, tags::NATIVE_OBJECT, Some(drop_object)) };
}

/// Makes the metatable that all objects of this type have, unless it is there.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values, and the type must be of a library that has passed
/// `check`.
pub(super) unsafe fn add_type(l: *mut lua_State, of: &'static ObjectType) {
    let key = key(of);
    // SAFETY: as above. Only this file uses keys with this tag. Luau copies the names.
    unsafe {
        if lua_rawgetptagged(l, LUA_REGISTRYINDEX, key, tags::NATIVE_TYPE_KEY) == LUA_TNIL {
            lua_createtable(l, 0, 2);
            // What `typeof` gives.
            lua_pushstring(l, c_text(&of.name).as_ptr());
            lua_setfield(l, -2, c"__type".as_ptr());
            push_functions(l, &of.methods);
            lua_setreadonly(l, -1, 1);
            lua_setfield(l, -2, c"__index".as_ptr());
            lua_setreadonly(l, -1, 1);
            lua_rawsetptagged(l, LUA_REGISTRYINDEX, key, tags::NATIVE_TYPE_KEY);
        }
        lua_settop(l, -2);
    }
}

/// # Safety
/// `l` must be running a call in a VM that is prepared and has the type, with room for a few values. The object must be of
/// that type, and nobody else may have it.
pub(crate) unsafe fn push(l: *mut lua_State, of: &'static ObjectType, object: *mut c_void) {
    let value = Stored {
        of,
        object: RefCell::new(Content::Here(object)),
    };
    // SAFETY: as above. Luau aligns the memory for any type of C. If there is none, this raises, and drops the value. Nothing
    // can raise between getting the memory and filling it.
    unsafe {
        lua_newuserdatatagged(l, size_of::<Stored>(), tags::NATIVE_OBJECT)
            .cast::<Stored>()
            .write(value);
        lua_rawgetptagged(l, LUA_REGISTRYINDEX, key(of), tags::NATIVE_TYPE_KEY);
        lua_setmetatable(l, -2);
    }
}

fn key(of: &'static ObjectType) -> *mut c_void {
    ptr::from_ref(of).cast_mut().cast()
}

/// What a script passed, if it is an object of a native module.
///
/// # Safety
/// `l` must be running a call, the index must be one that Luau allows, and what is there must stay there for as long as the
/// result is in use.
pub(crate) unsafe fn stored<'a>(l: *mut lua_State, argument: c_int) -> Option<&'a Stored> {
    // SAFETY: as above. Only `push` makes userdata with this tag. Luau never moves it, and keeps it as long as it is on the
    // stack.
    unsafe {
        lua_touserdatatagged(l, argument, tags::NATIVE_OBJECT)
            .cast::<Stored>()
            .as_ref()
    }
}

/// An argument that is in use until this is dropped. The content is always `Here`, until [`lend`](Self::lend) takes it.
pub(super) enum Held<'call> {
    Shared(Ref<'call, Content<*mut c_void>>),
    Changed(RefMut<'call, Content<*mut c_void>>),
    Taken(RefMut<'call, Content<*mut c_void>>),
}

impl<'call> Held<'call> {
    /// Raises an error in the script if it passed something else.
    pub fn new(state: &State<'call>, argument: c_int, kind: u32, of: &'static ObjectType) -> Self {
        let stored = state.native_object(argument);
        let Some(stored) = stored.filter(|stored| ptr::eq(stored.of, of)) else {
            // SAFETY: the library has passed `check`.
            state.refuse_type(argument, &unsafe { c_text(&of.name) })
        };
        // SAFETY: a name is there forever, and `check` has seen that it is a text.
        let name = unsafe { utf8(&of.name) };
        let held = if kind == kind::OBJECT_TO_READ {
            stored.object.try_borrow().map(Self::Shared).ok()
        } else {
            let content = stored.object.try_borrow_mut().ok();
            content.map(|content| match kind {
                kind::OBJECT_TO_CHANGE => Self::Changed(content),
                _ => Self::Taken(content),
            })
        };
        let held = held.unwrap_or_else(|| refuse_used(state, argument, name));
        if let Content::TakenBy(taker) = held.content() {
            refuse_taken(state, argument, name, taker)
        }
        held
    }

    fn content(&self) -> &Content<*mut c_void> {
        match self {
            Self::Shared(content) => content,
            Self::Changed(content) | Self::Taken(content) => content,
        }
    }

    /// Called once, when all arguments are held, so that none of them can be a wrong one any more.
    pub fn lend(&mut self, state: &State<'_>) -> *mut c_void {
        let Content::Here(object) = *self.content() else {
            unreachable!("`new` refuses it")
        };
        if let Self::Taken(content) = self {
            **content = Content::TakenBy(state.function_name());
        }
        object
    }
}
