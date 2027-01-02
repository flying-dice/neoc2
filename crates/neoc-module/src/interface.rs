//! What `neoc` and a native module know of each other. They are built apart, by different versions of Rust, so this must
//! stay as it is: any change needs a new name for [`ENTRY`], next to the old one. Only new [kinds](kind) can be added, with
//! a [`Payload`] that is no larger than now, and new bits in [`Function::flags`]. `neoc` refuses a module whose functions
//! have one that it does not know.
//!
//! A new kind inside of a [`Data`] is not seen before a call. From a module, `neoc` raises an error for one that it does not
//! know. To a module, `neoc` must never pass one unless the module has said that it knows it, such as by a flag: one built
//! before takes it for nothing.
//!
//! A [`Data`] is behind four declared kinds, and they differ in what it can be:
//!
//! - [`DATA`](kind::DATA): plain data, which can be a table. No integer is in it, at any depth.
//! - [`ITEM`](kind::ITEM), [`OPTIONAL_ITEM`](kind::OPTIONAL_ITEM) and [`KEY`](kind::KEY): one item, which is a [`BOOL`](kind::BOOL),
//!   [`F64`](kind::F64), [`TEXT`](kind::TEXT), [`BYTES`](kind::BYTES), [`U64`](kind::U64) or [`I64`](kind::I64). Only here can a `Data`
//!   be an integer, and never a table. An `OPTIONAL_ITEM` can also be [`NOTHING`](kind::NOTHING).
//!
//! - It is only data. A module calls nothing of `neoc` or Luau, and no error unwinds from one to the other.
//! - A `DATA`, a list of texts, an item that is a result and the map of an `ERROR` each have a limit: [`MOST_VALUES`] and [`MOST_TEXT_BYTES`].
//! - `neoc` checks the arguments before a call, by the kinds that the function says it takes.
//! - What an argument points to is there until `neoc` has read the result and called its `free`, if it has one. What a
//!   result points to is there as long, so it can point into an argument.
//! - `neoc` may call a function on any thread, and on several at once, but one that has an object only on the thread of its VM.
//!   A library is never unloaded.
//! - The length of a text is all of it. No zero needs to follow, and one inside belongs to the text. Texts are UTF-8, unless their
//!   kind says otherwise. Only the name of a function, module or type cannot have a zero in it.
//!
//! [`v2`] adds objects. What is here stays as it is beside it, so that a library has both and every `neoc` can load it.
//! [`HELD_ENTRY`], [`FLUSH_ENTRY`] and [`RELEASE_ENTRY`] are beside both too.

use std::{
    ffi::c_void,
    sync::atomic::{AtomicIsize, AtomicU32},
};

/// The symbol of a library, an [`Entry`]. [`export`](crate::export) must define a function with this name.
pub const ENTRY: &str = "neoc_module_v1";

/// The symbol of a library that says how much memory it holds, a [`HeldEntry`]. It is optional: a library without it works as
/// before, and an older `neoc` does not look for it.
pub const HELD_ENTRY: &str = "neoc_module_held_v1";

/// Returns the same address each time, which is there until the process ends. Null if the library has no number.
///
/// The number is how many bytes the library holds now outside of the sight of `neoc`. `neoc` only reads it, at any time and
/// from any thread. The library changes it atomically, for which relaxed order is enough. It is a hint for when to collect
/// garbage, and no limit, so it may be briefly behind.
pub type HeldEntry = extern "C" fn() -> *const AtomicIsize;

/// The symbol of a library that says which types it was built with, a [`TypesEntry`]. It is optional, and only for a library that
/// [`files::LOCATION`](crate::files::LOCATION) names.
pub const TYPES_ENTRY: &str = "neoc_module_types_v1";

/// Returns the number that `files::LOCATION` has too, if the types beside it are those of this library. After a build that failed,
/// they can be newer.
pub type TypesEntry = extern "C" fn() -> u64;

/// The symbol of a library that writes out what it has queued, a [`FlushEntry`]. It is optional: a library without it works as
/// before, and an older `neoc` does not look for it.
pub const FLUSH_ENTRY: &str = "neoc_module_flush_v1";

/// Writes out what the library had queued before the call, such as what a thread of its own still has to write to stdout.
/// Returns 1 if all of it is written, and 0 if not.
///
/// `neoc` calls it before the program ends, and before it asks something at the terminal. It can do so on any thread, at any time
/// after loading the library, several times, and at once with other calls into the library. It returns once `milliseconds` have
/// passed at the latest: `neoc` does not wait longer. It does not unwind, and it does not call `neoc`.
pub type FlushEntry = extern "C" fn(milliseconds: u32) -> u32;

/// The symbol of a library that lets go of what it has open for a VM, a [`ReleaseEntry`]. It is optional: a library without it
/// works as before, and an older `neoc` does not look for it.
pub const RELEASE_ENTRY: &str = "neoc_module_release_v1";

/// Lets go of what the library has open for the VM of the calling thread, such as files and pipes in a `thread_local!`.
///
/// `neoc` calls it only when that VM runs no more Luau because the program ends by `exit`: on the thread of the VM, after what was
/// printed is out, and before `neoc` waits for anything. It can do so several times, and on a thread that never used the library.
/// It does not call it before a question, nor at a normal end: there, Luau frees the objects first.
///
/// It does not wait, and does not touch what other threads have: their VMs still run. It does not unwind, and it does not call
/// `neoc`. Functions of the library may still run on other threads, and the [`FlushEntry`] comes after it.
pub type ReleaseEntry = extern "C" fn();

/// Returns the same module each time, which is there until the process ends. Null if the library has a bug.
pub type Entry = extern "C" fn() -> *const Module;

/// `neoc` refuses a function with more parameters.
pub const MAX_PARAMETERS: usize = 8;

/// `neoc` refuses a function that is in more modules than this, with the one of the library.
pub const DEEPEST_MODULE: usize = 100;

/// `neoc` refuses a library with more functions and modules together. One that is in several modules counts for each. The types of objects and
/// their methods count too.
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
    /// The [kinds](kind) of its arguments. For [listed](kind::LISTED) several results, theirs follow in the same array.
    pub parameters: List<u32>,
    /// The [kind] of what it returns, if it neither fails nor panics.
    pub result: u32,
    /// The [flags](flag) that hold for it, added up. `neoc` refuses a bit that it does not know, so one can also say that `call` is a
    /// function of another type.
    pub flags: u32,
    /// With [`flag::CAN_ASK`] it is a [`CallThatCanAsk`], cast to this type. Whoever calls it casts it back first.
    pub call: Call,
}

/// Gets as many arguments as the function has parameters, each of the kind for its place, and fills in the result.
pub type Call = unsafe extern "C" fn(arguments: *const Payload, result: *mut Returned);

/// What `call` of a function with [`flag::CAN_ASK`] is, in both interfaces. It gets what a [`Call`] gets, and first where to read whether
/// anybody still waits. That is there until it returns, and no longer.
pub type CallThatCanAsk =
    unsafe extern "C" fn(waiting: *const Waiting, arguments: *const Payload, result: *mut Returned);

/// Says whether anybody still waits for the result of one call. It is `neoc`'s: a module only reads it, through the pointer that it got, and
/// never writes, copies or makes one. No member can be added without a new flag, because a module built before would not know of it, and
/// one built after could get one without it.
#[repr(C)]
pub struct Waiting {
    /// 0 while somebody waits, and 1 once nobody does. It never goes back to 0. Read it atomically with acquire order, from any thread,
    /// until `call` returns.
    ///
    /// It is 1 from the moment `neoc` drops the call. It does so when a limit stops the request of the call, when a limit or its host ends
    /// the script, when the script fails for good, such as for lack of memory, and when a module fails while `vm.create` loads it. A script
    /// that only closes the coroutine drops nothing: `neoc` keeps that call until it has returned, so this stays 0.
    ///
    /// Nothing is woken when it changes. A function that blocks in the system stays there, and reads it when it is back.
    pub is_over: AtomicU32,
}

#[repr(C)]
pub struct Returned {
    /// The kind of the function's result, or [`kind::ERROR`] or [`kind::PANIC`]. [`kind::NOTHING`] also stands for [several
    /// results](kind::several) that are all missing.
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
    /// Only [`v2`] has it.
    pub object: *mut c_void,
    /// Of an [`ANYTHING`](kind::ANYTHING), so only [`v2`] has it: null if the script passed something that is no object. Else it
    /// points to a 0 that is there until `call` returns, and the library writes 1 there if it has dropped the value.
    pub is_dropped: *mut u32,
    pub optional: OptionalInteger,
    /// The first of as many payloads as [`kind::several`] says there are values, in their order. They stay as long as what they point to.
    pub several: *const Payload,
}

/// A 64-bit integer that may be missing. The kind says whether `bits` are those of a `u64` or of an `i64`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OptionalInteger {
    /// Anything if there is none.
    pub bits: u64,
    /// 0 if there is none, and 1 if there is. `neoc` raises an error for anything else.
    pub is_there: u64,
}

impl From<Option<u64>> for OptionalInteger {
    fn from(value: Option<u64>) -> Self {
        Self {
            bits: value.unwrap_or(0),
            is_there: value.is_some().into(),
        }
    }
}

/// A value of a kind that only it says, such as what a script can put into a table. Each side copies what it keeps.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Data {
    /// [`kind::NOTHING`], [`kind::F64`], [`kind::BOOL`], [`kind::TEXT`], [`kind::BYTES`], [`kind::LIST`] or [`kind::MAP`].
    /// An item, which is what [`kind::ITEM`], [`kind::OPTIONAL_ITEM`] and [`kind::KEY`] point to, can also be a [`kind::U64`]
    /// (`unsigned`) or [`kind::I64`] (`signed`), but no table. The [module docs](self) say which one can be where.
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

/// What else `neoc` must know to call a function. A bit that has a meaning here keeps it. A new one needs a name in `needs.rs`.
pub mod flag {
    /// It can take long. `neoc` calls it on another thread, and the script's other coroutines go on. If something stops the script, the
    /// function goes on, but one that has not started is not called any more. The end of `neoc` ends it wherever it is. `neoc` may call `free` of the result on yet another thread.
    pub const ON_THREAD: u32 = 1;
    /// The function has no code of its own: its [`name`](super::Function::name) says which function of `neoc` takes its place in the script's
    /// table, one of those in [`NeocFunction`](crate::NeocFunction). The library still calls nothing: it only says which ones it wants. Such a
    /// function has no parameters, the result [`kind::NOTHING`](super::kind::NOTHING) with the object 0, and no other flag. `neoc` refuses
    /// any other, a name that it does not know, and a method with this flag. It never calls [`call`](super::Function::call), which still must
    /// not be null: a stub that returns [`kind::PANIC`](super::kind::PANIC) will do. The meaning of a name never changes: a behaviour that is
    /// changed gets a new name.
    pub const FROM_NEOC: u32 = 2;
    /// Only for a method of [`v2`](super::v2): `for .. in object` calls it. The [module docs of `v2`](super::v2) say what else must hold.
    /// In v1, and on a function of a module, `neoc` refuses it.
    pub const STARTS_LOOP: u32 = 4;
    /// Only for the method of an iterator type of [`v2`](super::v2): it returns the next entry of a loop. As [`STARTS_LOOP`].
    pub const NEXT: u32 = 8;
    /// Only with [`ON_THREAD`]. The function can ask whether anybody still waits for its result, so its `call` is a
    /// [`CallThatCanAsk`](super::CallThatCanAsk). A `neoc` from before this refuses the library. Without [`ON_THREAD`] `neoc` refuses the
    /// function: a call that holds up the script is never dropped while it runs.
    pub const CAN_ASK: u32 = 16;
}

/// What a value is. A number that has a meaning here keeps it. A new one needs a name in `needs.rs`.
pub mod kind {
    /// Only what a call returns, or a [`Data`](super::Data). It has no payload.
    pub const NOTHING: u32 = 0;
    /// Only what a call returns, for a function that failed: `map`, with the texts `code` and `message`. A script gets a table with
    /// these, and with whatever else is in the map.
    pub const ERROR: u32 = 1;
    /// Only what a call returns: `text`, a message. For a bug in the function, for a wrong argument or a result out of range that
    /// the module has found itself, or for a function that this system does not have.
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
    /// `object`, of the type that [`v2::Value`](super::v2::Value) names: an argument that the function only reads, or a result.
    ///
    /// This and the next two have a meaning in [`v2`](super::v2) only. In v1 `neoc` refuses a function that has one.
    pub const OBJECT: u32 = 22;
    /// Only an argument: `object`, which the function can change.
    pub const OBJECT_TO_CHANGE: u32 = 23;
    /// Only an argument: `object`, which is the function's from now on.
    pub const OBJECT_TO_TAKE: u32 = 24;
    /// `optional`, a `u64` or nothing
    pub const OPTIONAL_U64: u32 = 25;
    /// `optional`, an `i64` or nothing
    pub const OPTIONAL_I64: u32 = 26;
    /// Only a result, and in [`v2`](super::v2) only: `object`, of the type that [`v2::Value`](super::v2::Value) names, or null if there is none,
    /// which a script gets as `nil`. A [`Returned::kind`](super::Returned::kind) of this kind has it too, also when there is an object.
    pub const OPTIONAL_OBJECT: u32 = 27;
    /// `data`: an argument or result that is one item, a value of a type that a script chooses. It is a [`BOOL`], [`F64`], [`TEXT`],
    /// [`BYTES`], [`U64`] or [`I64`] [`Data`](super::Data), and never [`NOTHING`].
    pub const ITEM: u32 = 28;
    /// Only a result: `data`, as for [`ITEM`], or a [`NOTHING`], which a script gets as `nil`.
    pub const OPTIONAL_ITEM: u32 = 29;
    /// Only an argument: `data`, as for [`ITEM`], that the module compares with others. `neoc` refuses NaN, which has no order.
    pub const KEY: u32 = 30;
    /// Only an argument, and in [`v2`](super::v2) only: `is_dropped`, any value of a script, for a function that does nothing with
    /// it but take it, such as Rust's `drop`. An object is the function's from now on, as far as the script can see. Of any other
    /// value, the library gets nothing. Its [`Value::object`](super::v2::Value::object) is 0.
    pub const ANYTHING: u32 = 31;

    // A kind of a single value must fit into one byte of those of several results.
    const _: () = assert!(ANYTHING < 1 << 8);

    /// How many values a result can have.
    pub const MOST_RESULTS: usize = 8;

    /// How many of them the kind of [several] results says itself. The kinds of more are listed behind the parameters.
    pub const MOST_IN_ONE_KIND: usize = 3;

    /// In the kind of several results: all of them can be missing together.
    pub const ALL_CAN_BE_MISSING: u32 = 1 << 24;

    /// In the kind of several results: the kinds of the values are listed behind the parameters, as [several] results say when.
    pub const LISTED: u32 = 1 << 25;

    /// The kind of a result that is 2 to 8 values, which a script gets one after the other. Only a result can be one.
    ///
    /// There are two forms. The listed one is for 4 to 8 values, and for 2 or 3 of which one or more is an [`OBJECT`] or an
    /// [`OPTIONAL_OBJECT`]. The compact one is for 2 or 3 values without an object, and `neoc` refuses these listed.
    ///
    /// In the compact form, the kind of the first one is in the lowest byte, that of the second in the next one, and that of the third,
    /// or 0, in the third one. The highest byte is 0, or 1 if all of them can be missing together. In C, for a `TEXT` and a `U64`
    /// that can be missing: `5 | 10 << 8 | 1 << 24`.
    ///
    /// In the listed form, the kind is [`LISTED`], with their number in the lowest byte, and [`ALL_CAN_BE_MISSING`] if so. All other
    /// bits are 0. Their kinds are in memory directly behind the last parameter of the function, in the array that `parameters.first`
    /// points to, one for each value in their order. `parameters.count` still counts only the parameters, so with `count` parameters
    /// and `n` values the array has `count + n` elements. Without parameters, `first` must point to the kinds of the values too. In
    /// the first interface an element is a `u32`, and in [`v2`](super::v2) a [`Value`](super::v2::Value) whose `object` is the place of
    /// its type for an object, and 0 for other kinds. The `object` of the function's own result stays 0. In C,
    /// for a function of the first interface that takes a `U32` and returns four values:
    ///
    /// ```c
    /// static const uint32_t kinds[] = { 9, /* the values: */ 5, 5, 10, 4 };
    /// /* parameters = { kinds, 1 }, result = 1u << 25 | 4 */
    /// ```
    ///
    /// A value can have each kind that a result of one value can have, but [`NOTHING`], [`ERROR`] and [`PANIC`]. Only
    /// [`v2`](super::v2) has objects, so in the first interface `neoc` refuses a function with one among its results. Who owns
    /// those objects, the [docs of `v2`](super::v2) say.
    ///
    /// [`Returned::kind`](super::Returned::kind) is this number, and `several` of the payload points to the values. If they are
    /// all missing, the kind is [`NOTHING`] instead, and a script gets one `nil`.
    ///
    /// # Panics
    /// If there are not 2 to 8 items, or one is no kind of a single value.
    pub const fn several(items: &[u32], all_can_be_missing: bool) -> u32 {
        assert!(
            items.len() >= 2 && items.len() <= MOST_RESULTS,
            "several results are 2 to 8"
        );
        let mut kind = if all_can_be_missing {
            ALL_CAN_BE_MISSING
        } else {
            0
        };
        let mut is_listed = items.len() > MOST_IN_ONE_KIND;
        let mut place = 0;
        while place < items.len() {
            // Only a list has room for the type of each.
            is_listed |= matches!(items[place], OBJECT | OPTIONAL_OBJECT);
            place += 1;
        }
        if is_listed {
            kind |= LISTED | items.len() as u32;
        }
        let mut place = 0;
        while place < items.len() {
            assert!(
                items[place] != NOTHING && !is_several(items[place]),
                "one of several results is one value"
            );
            if !is_listed {
                kind |= items[place] << (8 * place);
            }
            place += 1;
        }
        kind
    }

    /// The kinds of the values of 2 or 3 [`several`] results, and [`NOTHING`] after the last one. Not for [`LISTED`] ones.
    pub const fn items_of(several: u32) -> [u32; MOST_IN_ONE_KIND] {
        let [first, second, third, _] = several.to_le_bytes();
        [first as u32, second as u32, third as u32]
    }

    /// How many kinds of values are behind the parameters of a function with this result: none without [`LISTED`].
    pub const fn listed_count(kind: u32) -> usize {
        if kind & LISTED == 0 {
            0
        } else {
            kind.to_le_bytes()[0] as usize
        }
    }

    /// Whether this is the kind of 2 to 8 [`LISTED`] [`several`] results, with no bit that has no meaning here. Of 2 or 3, one
    /// must be an object, which only the listed kinds say.
    pub const fn is_listed_result(kind: u32) -> bool {
        let count = listed_count(kind);
        kind & !(ALL_CAN_BE_MISSING | 0xFF) == LISTED && count >= 2 && count <= MOST_RESULTS
    }

    /// Whether this is more than a kind of a single value.
    pub const fn is_several(kind: u32) -> bool {
        kind >= 1 << 8
    }

    /// Whether a function can give this for each step of a loop. Luau ends a loop where the first value is `nil`, so that one cannot be.
    /// Of [`several`] results, the others can be, but not all of them together. An entry has 3 values at most, and none of several is
    /// an object: this number does not say what the first of [`LISTED`] ones is.
    pub const fn can_be_entry(kind: u32) -> bool {
        let first = if is_several(kind) {
            if kind & (ALL_CAN_BE_MISSING | LISTED) != 0 {
                return false;
            }
            items_of(kind)[0]
        } else {
            kind
        };
        !matches!(
            first,
            NOTHING | DATA | OPTIONAL_U64 | OPTIONAL_I64 | OPTIONAL_OBJECT | OPTIONAL_ITEM
        )
    }
}

/// The second interface, with objects: values that stay in the library's memory, which scripts hold and pass back.
///
/// - `neoc` owns the handle that a script holds, and the library the value behind it. A result of the kind [`OBJECT`](kind::OBJECT) gives
///   the value to `neoc`, which must not have it already. It is apart from what [`Returned::free`] is for, so that never frees an object.
/// - Objects among [several results](kind::several) are the same. With a result of the kind that the function declares, each object in the
///   array that is not null is `neoc`'s from then on, also if `neoc` raises an error for one of the values. Each is a value of its own.
///   [`Returned::free`] frees only the array and the other payloads. With [`ERROR`](kind::ERROR) or [`PANIC`](kind::PANIC), the library
///   has freed what it made.
/// - `neoc` calls the [`free`](ObjectType::free) of the type exactly once for each object that it still has, always on the thread of its VM.
/// - An argument of the kind [`OBJECT_TO_TAKE`](kind::OBJECT_TO_TAKE) is the function's from the start of the call: it frees it, also if it fails
///   or panics, and `neoc` does not. Any other stays `neoc`'s, and is there until `neoc` has read the result and called its `free`.
/// - An argument of the kind [`ANYTHING`](kind::ANYTHING) can be an object of any type, also one of `neoc` or of another library, which
///   this one cannot free. So `neoc` keeps it: it takes the object away from the script from the start of the call, and the library gets
///   no pointer to it. It gets [`Payload::is_dropped`], and writes 1 there if it drops the value. Once the function has returned,
///   `neoc` frees the object if there is a 1, and never if there is still a 0, as after `std::mem::forget`. So the library still
///   calls nothing of `neoc`, and can keep nothing of the VM. An object that is in such an argument is in no other one.
/// - An object that a function only reads can be in several arguments of one call. One that it changes or takes is in one only.
/// - A null object is a bug of the library, but for an [`OPTIONAL_OBJECT`](kind::OPTIONAL_OBJECT).
/// - Only a function without [`flag::ON_THREAD`] can have one, or an [`ANYTHING`](kind::ANYTHING), so objects need not be safe on
///   several threads.
///
/// # Loops
///
/// A script can write `for entry in object do` for an object whose type says how, with two methods. Scripts see neither as a method. `neoc` refuses
/// a library that does not keep these rules when it loads it.
///
/// - The method with [`flag::STARTS_LOOP`] takes exactly its object, as an [`OBJECT`](kind::OBJECT), and returns an `OBJECT` of an iterator type.
///   A type has one such method at most.
/// - An iterator type has exactly one method, which has [`flag::NEXT`] and takes exactly its object, as an [`OBJECT_TO_CHANGE`](kind::OBJECT_TO_CHANGE).
///   It returns the next entry: [`Returned::kind`] is the kind that the method declares, or [`NOTHING`](kind::NOTHING) at the end. An
///   [`ERROR`](kind::ERROR) or [`PANIC`](kind::PANIC) is an error in the script, as from any function. It can only declare what [`kind::can_be_entry`] says: a result whose
///   first or only value cannot be `nil`, where Luau ends a loop. An entry has 3 values at most. Of several results, the later ones can be `nil`, but not all together.
///   An entry cannot be [`LISTED`](kind::LISTED), so an object is never one of several values of an entry.
/// - An iterator type is used nowhere else: not by another function, as an argument or a result, and not as an entry.
/// - Neither flag goes with the other one, or with any other flag.
/// - The iterator can point into the object that it was started from. `neoc` frees it before that object is changed, taken or freed, so the library
///   need not count who uses the object. An entry that is an object is the script's, and must not point into either.
/// - `neoc` calls the `NEXT` method no more once it has returned [`NOTHING`](kind::NOTHING).
pub mod v2 {
    use std::ffi::c_void;

    use super::{Call, List, Text};

    /// The symbol of a library that has this, an [`Entry`]. `neoc` takes it rather than [`ENTRY`](super::ENTRY).
    pub const ENTRY: &str = "neoc_module_v2";

    /// Returns the same library each time, which is there until the process ends. Null if it has a bug.
    pub type Entry = extern "C" fn() -> *const Library;

    #[repr(C)]
    pub struct Library {
        pub module: Module,
        pub types: List<ObjectType>,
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

    /// What an argument or result is.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Value {
        /// A [kind](super::kind).
        pub kind: u32,
        /// For an object, the place of its type in [`Library::types`]. 0 for other kinds, or `neoc` refuses the function.
        pub object: u32,
    }

    #[repr(C)]
    pub struct Function {
        pub name: Text,
        /// As [`super::Function::parameters`].
        pub parameters: List<Value>,
        /// What it returns, if it neither fails nor panics.
        pub result: Value,
        /// As [`super::Function::flags`].
        pub flags: u32,
        /// As [`super::Function::call`].
        pub call: Call,
    }

    #[repr(C)]
    pub struct ObjectType {
        /// What `typeof` gives in scripts, and errors name.
        pub name: Text,
        /// Scripts call them as `object:name()`, so an object of this type is their first argument, or `neoc` refuses the library.
        pub methods: List<Function>,
        /// No flag has a meaning yet, so `neoc` refuses any bit.
        pub flags: u32,
        /// Gets an object of this type, which nothing uses after this. It must not unwind.
        pub free: unsafe extern "C" fn(object: *mut c_void),
    }
}

// Both sides are built apart, so none of these can get another size. A new field would be read wrongly without an error, above all in a list.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<List<u8>>() == 16);
    assert!(size_of::<Module>() == 48);
    assert!(size_of::<Function>() == 48);
    assert!(size_of::<Payload>() == 16);
    assert!(size_of::<Returned>() == 40);
    assert!(size_of::<Data>() == 24);
    assert!(size_of::<NamedData>() == 40);
    assert!(size_of::<v2::Library>() == 64);
    assert!(size_of::<v2::Module>() == 48);
    assert!(size_of::<v2::Value>() == 8);
    assert!(size_of::<v2::Function>() == 56);
    assert!(size_of::<v2::ObjectType>() == 48);
};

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

    /// The `count` values that follow the items in the same array, such as the [listed](kind::listed_count) kinds of
    /// results behind the parameters.
    ///
    /// # Safety
    /// As for [`items`](Self::items), and `first` must point into an array that has `count` more values after the items.
    pub unsafe fn behind<'a>(&self, count: usize) -> &'a [T] {
        if count == 0 {
            return &[];
        }
        // SAFETY: as above.
        unsafe { std::slice::from_raw_parts(self.first.add(self.count), count) }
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
