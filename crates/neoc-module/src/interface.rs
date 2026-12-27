//! What `neoc` and a native module know of each other. They are built apart, by different versions of Rust, so this must
//! stay as it is: any change needs a new name for [`ENTRY`], next to the old one. Only new [kinds](kind) can be added, with
//! a [`Payload`] that is no larger than now, and new bits in [`Function::flags`]. `neoc` refuses a module whose functions
//! have one that it does not know.
//!
//! A new kind inside of a [`Data`] is not seen before a call. From a module, `neoc` raises an error for one that it does not
//! know. To a module, `neoc` must never pass one unless the module has said that it knows it, such as by a flag: one built
//! before takes it for nothing.
//!
//! - It is only data. A module calls nothing of `neoc` or Luau, and no error unwinds from one to the other.
//! - A `DATA`, a list of texts and the map of an `ERROR` each have a limit: [`MOST_VALUES`] and [`MOST_TEXT_BYTES`].
//! - `neoc` checks the arguments before a call, by the kinds that the function says it takes.
//! - What an argument points to is there until `neoc` has read the result and called its `free`, if it has one. What a
//!   result points to is there as long, so it can point into an argument.
//! - `neoc` may call a function on any thread, and on several at once. A library is never unloaded.
//! - The length of a text is all of it. No zero needs to follow, and one inside belongs to the text. Texts are UTF-8, unless their
//!   kind says otherwise. Only the name of a function or module cannot have a zero in it.

use std::ffi::c_void;

/// The one symbol of a library, an [`Entry`]. [`export`](crate::export) must define a function with this name.
pub const ENTRY: &str = "neoc_module_v1";

/// Returns the same module each time, which is there until the process ends. Null if the library has a bug.
pub type Entry = extern "C" fn() -> *const Module;

/// `neoc` refuses a function with more parameters.
pub const MAX_PARAMETERS: usize = 8;

/// `neoc` refuses a function that is in more modules than this, with the one of the library.
pub const DEEPEST_MODULE: usize = 100;

/// `neoc` refuses a library with more functions and modules together. One that is in several modules counts for each.
pub const MOST_FUNCTIONS_AND_MODULES: usize = 1 << 16;

/// `neoc` refuses a library whose names have more bytes together, counted the same way.
pub const MOST_NAME_BYTES: usize = 1 << 20;

/// How many values one argument or result with lists or maps can have, with the outermost one. `neoc` raises an error for more. One that is
/// in several places counts for each.
pub const MOST_VALUES: usize = 1 << 22;

/// How many bytes its texts and names can have together, counted the same way.
pub const MOST_TEXT_BYTES: usize = 1 << 28;

/// How many lists and maps can be in each other, with the outermost and the innermost one, in both directions. `neoc` raises an error for more.
pub const DEEPEST_DATA: usize = 100;

/// `count` values, one after another. The pointer can be anything if there are none.
#[repr(C)]
pub struct List<T> {
    pub first: *const T,
    pub count: usize,
}

pub type Text = List<u8>;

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
    /// The [kinds](kind) of its arguments.
    pub parameters: List<u32>,
    /// The [kind] of what it returns, if it neither fails nor panics.
    pub result: u32,
    /// The [flags](flag) that hold for it, added up. `neoc` refuses a bit that it does not know, so one can also say that `call` is a
    /// function of another type.
    pub flags: u32,
    pub call: Call,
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

/// What else `neoc` must know to call a function. A bit that has a meaning here keeps it.
pub mod flag {
    /// It can take long. `neoc` calls it on another thread, and the script's other coroutines go on. If something stops the script, the
    /// function goes on, but one that has not started is not called any more. The end of `neoc` ends it wherever it is. `neoc` may call `free` of the result on yet another thread.
    pub const ON_THREAD: u32 = 1;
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
}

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
