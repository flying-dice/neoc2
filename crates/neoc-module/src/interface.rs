//! What `neoc` and a native module know of each other. They are built apart, by different versions of Rust, so this must
//! stay as it is: any change needs a new name for [`ENTRY`], next to the old one. Only new [kinds](kind) can be added, with
//! a [`Payload`] that is no larger than now, and new bits in [`Function::flags`] and [`ObjectType::flags`]. `neoc` refuses a
//! module with one that it does not know.
//!
//! A new kind inside of a [`Data`] is not seen before a call. From a module, `neoc` raises an error for one that it does not
//! know. To a module, `neoc` must never pass one unless the module has said that it knows it, such as by a flag: one built
//! before takes it for nothing.
//!
//! - It is only data. A module calls nothing of `neoc` or Luau, and no error unwinds from one to the other.
//! - `neoc` checks the arguments before a call, by the kinds that the function says it takes.
//! - What an argument points to is there until `neoc` has read the result and called its `free`, if it has one. What a
//!   result points to is there as long, so it can point into an argument.
//! - `neoc` may call a function on any thread, and on several at once. A library is never unloaded.
//! - The length of a text is all of it. No zero needs to follow, and one inside belongs to the text. Texts are UTF-8, unless their
//!   kind says otherwise.

use std::{ffi::c_void, ptr};

/// The one symbol of a library, an [`Entry`]. [`export`](crate::export) must define a function with this name.
pub const ENTRY: &str = "neoc_module_v1";

/// Returns the same library each time, which is there until the process ends. Null if it has a bug.
pub type Entry = extern "C" fn() -> *const Library;

/// `neoc` refuses a function with more parameters.
pub const MAX_PARAMETERS: usize = 8;

/// `neoc` refuses a function that is in more modules than this, with the one of the library.
pub const DEEPEST_MODULE: usize = 100;

/// How many lists and maps can be around a [`Data`] in the end, for both directions.
pub const DEEPEST_DATA: usize = 100;

/// `count` values, one after another. The pointer can be anything if there are none.
#[repr(C)]
pub struct List<T> {
    pub first: *const T,
    pub count: usize,
}

pub type Text = List<u8>;

#[repr(C)]
pub struct Library {
    /// Without a name.
    pub module: Module,
    pub types: List<ObjectType>,
}

/// Values that scripts hold without seeing into them. A script writes `value:name()` for a method.
#[repr(C)]
pub struct ObjectType {
    /// What scripts and errors call it.
    pub name: Text,
    /// Each takes the object as its first argument.
    pub methods: List<Function>,
    /// What else `neoc` must know to hold one. Zero: there is nothing yet. `neoc` refuses a bit that it does not know.
    pub flags: u32,
    /// Called once for an object that `neoc` has, when no script can reach it any more. It can be on another thread than
    /// the last call.
    pub drop: unsafe extern "C" fn(object: *mut c_void),
}

/// A table in scripts.
#[repr(C)]
pub struct Module {
    /// Empty for the module of the library.
    pub name: Text,
    pub functions: List<Function>,
    /// The tables in this one.
    pub modules: List<Module>,
}

#[repr(C)]
pub struct Function {
    pub name: Text,
    /// The types of its arguments.
    pub parameters: List<Type>,
    /// What it returns, if it neither fails nor panics.
    pub result: Type,
    /// What else `neoc` must know to call it. Zero: there is nothing yet. `neoc` refuses a bit that it does not know.
    pub flags: u32,
    pub call: Call,
}

#[repr(C)]
pub struct Type {
    /// The [kind].
    pub kind: u32,
    /// One of the [`Library::types`] for a kind of object, null for all others.
    pub object: *const ObjectType,
}

/// Gets as many arguments as the function has parameters, each of the kind for its place, and fills in the result.
pub type Call = unsafe extern "C" fn(arguments: *const Payload, result: *mut Returned);

#[repr(C)]
pub struct Returned {
    /// The kind of the function's result, or [`kind::ERROR`] or [`kind::PANIC`].
    pub kind: u32,
    pub payload: Payload,
    /// Called once with `owner`, when the payload is no longer needed.
    pub free: Option<unsafe extern "C" fn(owner: *mut c_void)>,
    pub owner: *mut c_void,
}

/// The [kind] says which one it is.
#[repr(C)]
#[derive(Clone, Copy)]
pub union Payload {
    pub number: f64,
    pub signed: i64,
    pub unsigned: u64,
    pub text: Text,
    pub texts: List<Text>,
    pub object: *mut c_void,
    pub data: *const Data,
    pub list: List<Data>,
    pub map: List<NamedData>,
}

/// A value of a kind that only it says, such as what a script can put into a table. Each side copies what it keeps.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Data {
    /// [`kind::NOTHING`], [`kind::F64`], [`kind::BOOL`], [`kind::TEXT`], [`kind::BYTES`], [`kind::LIST`] or [`kind::MAP`].
    ///
    /// `neoc` passes a text as `TEXT` if it is UTF-8, and else as `BYTES`. An empty table can be a
    /// `LIST` or a `MAP`, and `neoc` passes it as a `LIST`: take that for an empty map where you want one. A module can return both.
    pub kind: u32,
    pub payload: Payload,
}

#[repr(C)]
pub struct NamedData {
    pub name: Text,
    pub value: Data,
}

/// What a value is. A number that has a meaning here keeps it.
pub mod kind {
    /// Only what a call returns, or a [`Data`](super::Data). It has no payload.
    pub const NOTHING: u32 = 0;
    /// Only what a call returns, for a function that failed: `map`, with the texts `code` and `message`. A script gets a table with
    /// these, and with whatever else is in the map.
    pub const ERROR: u32 = 1;
    /// Only what a call returns, for a bug in the function: `text`, a message.
    pub const PANIC: u32 = 2;
    /// `number`
    pub const F64: u32 = 3;
    /// `unsigned`, 0 or 1
    pub const BOOL: u32 = 4;
    /// `text`
    pub const TEXT: u32 = 5;
    /// `text`, which need not be UTF-8
    pub const BYTES: u32 = 6;
    /// `unsigned`
    pub const U8: u32 = 7;
    /// `unsigned`
    pub const U16: u32 = 8;
    /// `unsigned`
    pub const U32: u32 = 9;
    /// `unsigned`
    pub const U64: u32 = 10;
    /// `unsigned`
    pub const USIZE: u32 = 11;
    /// `signed`
    pub const I8: u32 = 12;
    /// `signed`
    pub const I16: u32 = 13;
    /// `signed`
    pub const I32: u32 = 14;
    /// `signed`
    pub const I64: u32 = 15;
    /// `signed`
    pub const ISIZE: u32 = 16;
    /// Only a result: `texts`
    pub const LIST_OF_TEXT: u32 = 17;
    /// Only a result: `texts`, which need not be UTF-8
    pub const LIST_OF_BYTES: u32 = 18;
    /// `data`. A script can leave it out for an argument, and gets `nil` for a [`NOTHING`].
    pub const DATA: u32 = 19;
    /// Only a [`Data`](super::Data): `list`. In a table, a script does not see a [`NOTHING`] in it.
    pub const LIST: u32 = 20;
    /// Only a [`Data`](super::Data): `map`, in any order, with no name twice.
    pub const MAP: u32 = 21;
    /// `object`, which the other side has from then on: `neoc` that of a result, the module that of an argument.
    pub const OBJECT: u32 = 22;
    /// Only an argument: `object`, which nobody changes during the call.
    pub const OBJECT_TO_READ: u32 = 23;
    /// Only an argument: `object`, which nobody else uses during the call.
    pub const OBJECT_TO_CHANGE: u32 = 24;
}

impl Type {
    /// For every kind but those of objects.
    pub const fn plain(kind: u32) -> Self {
        Self {
            kind,
            object: ptr::null(),
        }
    }
}

// SAFETY: it leads to an `ObjectType`, which is there for every thread, as promised above.
unsafe impl Sync for Type {}
// SAFETY: as above.
unsafe impl Send for Type {}

impl<T> List<T> {
    pub const fn new(items: &[T]) -> Self {
        Self {
            first: items.as_ptr(),
            count: items.len(),
        }
    }

    /// # Safety
    /// The list must come from the other side as promised above, and `'a` must end before what it points to does.
    pub unsafe fn items<'a>(&self) -> &'a [T] {
        if self.count == 0 {
            return &[];
        }
        // SAFETY: as above.
        unsafe { std::slice::from_raw_parts(self.first, self.count) }
    }
}

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for List<T> {}

// SAFETY: a list is read only, and what it points to is there for every thread, as promised above.
unsafe impl<T: Sync> Sync for List<T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Send for List<T> {}
