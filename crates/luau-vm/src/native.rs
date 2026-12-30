//! Modules of libraries that were built apart from this program, as [`neoc_module::interface`] says.

use std::{
    ffi::{CString, c_int, c_void},
    io, mem,
    pin::Pin,
    ptr,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    task::{Context, Poll},
};

mod copies;
pub(crate) mod data;
mod objects;
mod offers;
#[cfg(test)]
mod tests;

use copies::{Copies, NoRoom};
use luau_sys::*;
use neoc_module::{
    KeptData, NeocFunction,
    interface::{
        self, CallThatCanAsk, DEEPEST_MODULE, Function, List, MAX_PARAMETERS,
        MOST_FUNCTIONS_AND_MODULES, MOST_NAME_BYTES, Module, NamedData, OptionalInteger, Payload,
        Returned, Text, flag, kind,
        v2::{self, ObjectType, Value as Signature},
    },
};
use objects::{
    Held, Holding, LIBRARY_DATA, Objects, has_type, is_held, is_iterator, is_object_argument,
    is_object_result,
};
pub use offers::NativeOffer;
use tokio::{
    runtime::{Builder, Handle, Runtime},
    sync::Semaphore,
    task::{JoinError, JoinHandle},
};

use crate::{
    integer::add_types,
    limits::{HeldByCall, collect, hold_for_call, no_room_for_call, room_for_call},
    schedule::{Call, Finish},
    state::{
        self, NO_MEMORY, State, async_c_function, c_function, set_function, set_function_with_data,
    },
    tasks::with_tasks,
    typed::{Argument, Value, catch_panic, raise_panic_message},
    vm::Vm,
};

/// The kinds with one type in Rust, for arguments and results: what it is, and how a payload has it. The others have their own places:
///
/// - `DATA` is in `data.rs`, and so are `ITEM`, `OPTIONAL_ITEM` and `KEY`, whose values can be of several types.
/// - An optional 64-bit integer has its `OPTIONAL_` kind in each function of this macro.
/// - Several results are in `is_result` and `gives_integer_types`, and in `needs_integer_types` and `give` of this macro, which give
///   each as one. Those of a function with objects are given in `objects.rs`.
/// - `ANYTHING` is only an argument, of the second interface. It is in `objects.rs`, as it can be an object.
/// - What only a result can be is in `is_result` and `give` of this macro: `NOTHING`, `LIST_OF_TEXT` and `LIST_OF_BYTES`.
/// - `ERROR` and `PANIC` are in `give_or_raise`.
macro_rules! kinds {
    ($($KIND:ident, $Type:ty, $to_payload:expr, $from_payload:expr;)*) => {
        fn is_argument(kind: u32) -> bool {
            matches!(
                kind,
                kind::DATA
                    | kind::OPTIONAL_U64
                    | kind::OPTIONAL_I64
                    | kind::ITEM
                    | kind::KEY
                    $(| kind::$KIND)*
            )
        }

        /// Whether this is a result of one value, but for an object.
        fn is_single_result(kind: u32) -> bool {
            is_argument(kind) && kind != kind::KEY
                || matches!(
                    kind,
                    kind::NOTHING | kind::LIST_OF_TEXT | kind::LIST_OF_BYTES | kind::OPTIONAL_ITEM
                )
        }

        /// Whether the VM must know the types of integers for this result.
        fn needs_integer_types(kind: u32) -> bool {
            match kind {
                $(kind::$KIND => <$Type as Value>::NEEDS_INTEGER_TYPES,)*
                kind::OPTIONAL_U64 | kind::OPTIONAL_I64 | kind::ITEM | kind::OPTIONAL_ITEM => true,
                _ => kind::is_several(kind) && kind::items_of(kind).into_iter().any(needs_integer_types),
            }
        }

        /// Raises an error in the script if it passed something else. `keep` gets the text of an item, which is Luau's.
        fn read(
            state: &State<'_>,
            argument: c_int,
            kind: u32,
            copies: &mut Copies,
            keep: &impl Fn(&mut Copies, Text) -> Result<Text, NoRoom>,
        ) -> Result<Payload, NoRoom> {
            Ok(match kind {
                kind::DATA => data::read(state, argument, copies)?,
                kind::ITEM | kind::KEY => {
                    data::read_item(state, argument, kind == kind::KEY, copies, keep)?
                }
                $(kind::$KIND => {
                    // What this points to is Luau's, and not in `held`.
                    let mut held = <$Type as Argument>::hold(state, argument);
                    $to_payload(<$Type as Argument>::lend(&mut held))
                },)*
                kind::OPTIONAL_U64 => {
                    optional(<Option<u64> as Argument>::hold(state, argument))
                }
                kind::OPTIONAL_I64 => {
                    let value = <Option<i64> as Argument>::hold(state, argument);
                    optional(value.map(i64::cast_unsigned))
                }
                _ => unreachable!("`Check` refuses what is not in the list"),
            })
        }

        /// # Safety
        /// The payload must be of this kind, and what it points to must stay there during the call. The kind must have passed
        /// `Check`.
        // Or else `give_or_raise`, which there are several of, calls it, and each call of a script costs more.
        #[inline(always)]
        unsafe fn give<'call, F: Callee>(
            state: State<'call>,
            function: &'static F,
            kind: u32,
            payload: &Payload,
        ) -> state::Returned<'call> {
            // SAFETY: as above.
            unsafe {
                match kind {
                    kind::DATA => data::give(state, &*payload.data),
                    kind::ITEM | kind::OPTIONAL_ITEM => {
                        data::give_item(state, payload.data, kind == kind::OPTIONAL_ITEM)
                    }
                    $(kind::$KIND => <$Type as Value>::give($from_payload(payload), state),)*
                    kind::NOTHING => <()>::give((), state),
                    kind::LIST_OF_TEXT | kind::LIST_OF_BYTES => {
                        data::give_texts(state, payload.texts.items())
                    }
                    kind::OPTIONAL_U64 => give_optional::<u64>(state, payload.optional, |bits| bits),
                    kind::OPTIONAL_I64 => {
                        give_optional::<i64>(state, payload.optional, u64::cast_signed)
                    }
                    // What is left that `Check` passes.
                    _ => give_several(state, function, kind, payload.several),
                }
            }
        }
    };
}

kinds! {
    F64, f64, |number| Payload { number }, |payload: &Payload| payload.number;
    BOOL, bool, |value: bool| Payload { unsigned: value.into() }, |payload: &Payload| payload.unsigned != 0;
    TEXT, &str, |text: &str| Payload { text: List::new(text.as_bytes()) }, |payload: &Payload| utf8(&payload.text);
    BYTES, &[u8], |text| Payload { text: List::new(text) }, |payload: &Payload| payload.text.items();
    U8, u8, |value: u8| Payload { unsigned: value.into() }, |payload: &Payload| payload.unsigned as u8;
    U16, u16, |value: u16| Payload { unsigned: value.into() }, |payload: &Payload| payload.unsigned as u16;
    U32, u32, |value: u32| Payload { unsigned: value.into() }, |payload: &Payload| payload.unsigned as u32;
    U64, u64, |unsigned| Payload { unsigned }, |payload: &Payload| payload.unsigned;
    USIZE, usize, |value| Payload { unsigned: value as u64 }, |payload: &Payload| payload.unsigned as usize;
    I8, i8, |value: i8| Payload { signed: value.into() }, |payload: &Payload| payload.signed as i8;
    I16, i16, |value: i16| Payload { signed: value.into() }, |payload: &Payload| payload.signed as i16;
    I32, i32, |value: i32| Payload { signed: value.into() }, |payload: &Payload| payload.signed as i32;
    I64, i64, |signed| Payload { signed }, |payload: &Payload| payload.signed;
    ISIZE, isize, |value| Payload { signed: value as i64 }, |payload: &Payload| payload.signed as isize;
}

/// The flags of the methods that a loop calls. Scripts do not get them.
const LOOP_FLAGS: u32 = flag::STARTS_LOOP | flag::NEXT;

fn optional(bits: Option<u64>) -> Payload {
    Payload {
        optional: bits.into(),
    }
}

/// `nil` if the integer is not there.
fn give_optional<'call, T: Value>(
    state: State<'call>,
    optional: OptionalInteger,
    from_bits: fn(u64) -> T::During<'call>,
) -> state::Returned<'call> {
    match optional.is_there {
        0 => state.return_nil(),
        1 => T::give(from_bits(optional.bits), state),
        _ => refuse_result(&state),
    }
}

/// Gives each of several results as it would be given alone.
///
/// # Safety
/// `kind` must be the several results that `function` has, which has passed `Check`, and `values` null or what it has returned,
/// which must stay there during the call.
// `give` calls this for its own values, so it cannot be inlined there.
#[inline(never)]
unsafe fn give_several<'call, F: Callee>(
    state: State<'call>,
    function: &'static F,
    kind: u32,
    values: *const Payload,
) -> state::Returned<'call> {
    if values.is_null() {
        refuse_result(&state)
    }
    let each = |state: State<'call>, (place, item): (usize, u32)| {
        // SAFETY: as above, there is a value for each item.
        unsafe { give(state, function, item, &*values.add(place)) }
    };
    if kind::listed_count(kind) == 0 {
        let items = kind::items_of(kind).into_iter();
        let items = items.take_while(|item| *item != kind::NOTHING);
        // There are few, so the stack has room for them.
        state.return_each(items.enumerate(), each)
    } else {
        // SAFETY: the call is running.
        unsafe { luaL_checkstack(state.as_raw(), LUA_MINSTACK, c"results".as_ptr()) };
        // SAFETY: as above.
        let items = unsafe { function.listed() }.map(|value| value.kind);
        state.return_each(items.enumerate(), each)
    }
}

/// Two or three kinds of one value each, without a gap, and no bit that has no meaning here.
fn are_known_results(kind: u32) -> bool {
    let items = kind::items_of(kind);
    let count = items
        .iter()
        .take_while(|item| **item != kind::NOTHING)
        .count();
    let can_be_missing = kind & kind::ALL_CAN_BE_MISSING != 0;
    count >= 2
        && items[..count].iter().all(|item| is_single_result(*item))
        // A gap, or a bit more, would not come out again.
        && kind::several(&items[..count], can_be_missing) == kind
}

/// As [`are_known_results`], for a function whose values are listed behind its parameters. Some can be objects, if the interface
/// has them. `Check` looks at their types with those of [`object_values`].
fn are_known_listed_results<F: Callee>(function: &'static F) -> bool {
    let kind = function.result().kind;
    if !kind::is_listed_result(kind) {
        return false;
    }
    let mut has_object = false;
    // SAFETY: the library has as many as this, which is checked above, behind the parameters.
    let are_known = unsafe { function.listed() }.all(|value| {
        if F::CAN_HAVE_OBJECTS && is_object_result(value.kind) {
            has_object = true;
            return true;
        }
        value.object == 0 && value.kind != kind::NOTHING && is_single_result(value.kind)
    });
    // Without an object, 2 or 3 values are not listed.
    are_known && (has_object || kind::listed_count(kind) > kind::MOST_IN_ONE_KIND)
}

fn is_result<F: Callee>(function: &'static F) -> bool {
    let kind = function.result().kind;
    if kind & kind::LISTED == 0 {
        is_single_result(kind) || are_known_results(kind)
    } else {
        are_known_listed_results(function)
    }
}

/// Whether the VM must know the types of integers for the results of this function, which has passed `Check`.
fn gives_integer_types<F: Callee>(function: &'static F) -> bool {
    let kind = function.result().kind;
    if kind::listed_count(kind) == 0 {
        needs_integer_types(kind)
    } else {
        // SAFETY: `Check` has passed it.
        unsafe { function.listed() }.any(|value| needs_integer_types(value.kind))
    }
}

/// A table in scripts, of either interface.
trait Table: Sized + 'static {
    type Function: Callee;

    fn name(&self) -> &Text;
    fn functions(&self) -> &List<Self::Function>;
    fn modules(&self) -> &List<Self>;
}

/// What [`Check`], [`set_functions`] and a call need of a function, of either interface.
trait Callee: Sync + 'static {
    /// Only then can a parameter or the result be an object.
    const CAN_HAVE_OBJECTS: bool;
    /// The flags that the interface has.
    const KNOWN_FLAGS: u32;

    fn name(&self) -> &Text;
    fn parameters(&'static self) -> impl ExactSizeIterator<Item = Signature>;
    fn result(&self) -> Signature;
    /// The values of a result of the kind [`LISTED`](kind::LISTED), which are behind the parameters.
    ///
    /// # Safety
    /// The library must have as many there as [`kind::listed_count`] says for the result.
    unsafe fn listed(&'static self) -> impl Iterator<Item = Signature>;
    fn flags(&self) -> u32;
    fn call(&self) -> interface::Call;
    /// The types of objects of the library of the function that is running.
    fn types(state: &State<'_>) -> &'static [ObjectType];
}

impl Table for Module {
    type Function = Function;

    fn name(&self) -> &Text {
        &self.name
    }

    fn functions(&self) -> &List<Function> {
        &self.functions
    }

    fn modules(&self) -> &List<Self> {
        &self.modules
    }
}

impl Table for v2::Module {
    type Function = v2::Function;

    fn name(&self) -> &Text {
        &self.name
    }

    fn functions(&self) -> &List<v2::Function> {
        &self.functions
    }

    fn modules(&self) -> &List<Self> {
        &self.modules
    }
}

/// Without a type of its own, what a value is says only its kind.
fn plain(kind: u32) -> Signature {
    Signature { kind, object: 0 }
}

impl Callee for Function {
    const CAN_HAVE_OBJECTS: bool = false;
    const KNOWN_FLAGS: u32 = flag::ON_THREAD | flag::FROM_NEOC | flag::CAN_ASK;

    fn name(&self) -> &Text {
        &self.name
    }

    fn parameters(&'static self) -> impl ExactSizeIterator<Item = Signature> {
        // SAFETY: the function comes from a library that is never unloaded.
        let kinds = unsafe { self.parameters.items() };
        kinds.iter().map(|kind| plain(*kind))
    }

    fn result(&self) -> Signature {
        plain(self.result)
    }

    unsafe fn listed(&'static self) -> impl Iterator<Item = Signature> {
        // SAFETY: as above, and the pointer is that of the whole array.
        let kinds = unsafe { self.parameters.behind(kind::listed_count(self.result)) };
        kinds.iter().map(|kind| plain(*kind))
    }

    fn flags(&self) -> u32 {
        self.flags
    }

    fn call(&self) -> interface::Call {
        self.call
    }

    fn types(_: &State<'_>) -> &'static [ObjectType] {
        &[]
    }
}

impl Callee for v2::Function {
    const CAN_HAVE_OBJECTS: bool = true;
    const KNOWN_FLAGS: u32 = flag::ON_THREAD | flag::FROM_NEOC | flag::CAN_ASK | LOOP_FLAGS;

    fn name(&self) -> &Text {
        &self.name
    }

    fn parameters(&'static self) -> impl ExactSizeIterator<Item = Signature> {
        // SAFETY: the function comes from a library that is never unloaded.
        unsafe { self.parameters.items() }.iter().copied()
    }

    fn result(&self) -> Signature {
        self.result
    }

    unsafe fn listed(&'static self) -> impl Iterator<Item = Signature> {
        // SAFETY: as above, and the pointer is that of the whole array.
        unsafe { self.parameters.behind(kind::listed_count(self.result.kind)) }
            .iter()
            .copied()
    }

    fn flags(&self) -> u32 {
        self.flags
    }

    fn call(&self) -> interface::Call {
        self.call
    }

    fn types(state: &State<'_>) -> &'static [ObjectType] {
        let library: *const v2::Library = state.data(LIBRARY_DATA).cast();
        // SAFETY: `push` gave each function of such a library this data, which has passed `Check` and is there forever.
        unsafe { (*library).types.items() }
    }
}

/// The functions of a library that is loaded into this process.
pub struct NativeModule {
    interface: Interface,
    /// The functions of neoc that are somewhere in its tables, each once.
    from_neoc: Vec<NeocFunction>,
}

/// The interface by which it was loaded.
enum Interface {
    V1(&'static Module),
    V2(&'static v2::Library),
}

impl NativeModule {
    /// Returns an error if:
    ///
    /// - there is no module, or this program is too old for it
    /// - a name in it is not UTF-8 or has a zero byte
    /// - it has more than [`MOST_FUNCTIONS_AND_MODULES`] or [`MOST_NAME_BYTES`]
    /// - modules are in each other deeper than [`DEEPEST_MODULE`], or a function takes more than [`MAX_PARAMETERS`]
    ///
    /// # Safety
    /// The module must come from an [`Entry`](neoc_module::interface::Entry) that keeps every promise of the
    /// interface, in a library that is never unloaded.
    pub unsafe fn new(module: *const Module) -> Result<Self, String> {
        // SAFETY: as above.
        unsafe {
            let module = module.as_ref().ok_or(NO_MODULE)?;
            let mut check = Check::new(&[]);
            check.module(module, 1)?;
            Ok(Self {
                interface: Interface::V1(module),
                from_neoc: check.from_neoc,
            })
        }
    }

    /// As [`Self::new`], for a library with the second interface, which has objects. Also returns an error if a function on another thread
    /// has one, an object is of a type that the library does not have, a method does not take its object first, or the two methods of a
    /// loop are not as [`interface::v2`] says.
    ///
    /// # Safety
    /// As [`Self::new`], with an [`Entry`](neoc_module::interface::v2::Entry).
    pub unsafe fn new_v2(library: *const v2::Library) -> Result<Self, String> {
        // SAFETY: as above.
        unsafe {
            let library = library.as_ref().ok_or(NO_MODULE)?;
            let types = library.types.items();
            let mut check = Check::new(types);
            check.module(&library.module, 1)?;
            check.types()?;
            Ok(Self {
                interface: Interface::V2(library),
                from_neoc: check.from_neoc,
            })
        }
    }

    /// Fails if it has a function of neoc that is not one of these.
    pub(crate) fn expect_offered(&self, offers: &[NativeOffer]) -> Result<(), String> {
        let is_missing = |function: &&NeocFunction| offer_of(offers, **function).is_none();
        match self.from_neoc.iter().find(is_missing) {
            Some(function) => Err(format!(
                "'{}' is not offered by this program",
                function.name()
            )),
            None => Ok(()),
        }
    }

    /// Leaves a table with the functions on top of `l`.
    ///
    /// # Safety
    /// `l` must be running a protected call, in a VM that offers what [`Self::expect_offered`] has looked for.
    pub(crate) unsafe fn push(self, l: *mut lua_State) {
        // SAFETY: as above, and `new` or `new_v2` has checked the module.
        unsafe {
            luaL_checkstack(l, LUA_MINSTACK, c"a native module".as_ptr());
            match self.interface {
                Interface::V1(module) => push(l, module, None),
                Interface::V2(library) => {
                    objects::prepare_types(l, library);
                    push(l, &library.module, Some(ptr::from_ref(library).cast()));
                }
            }
        }
    }
}

const NO_MODULE: &str = "it could not make its module";

/// Finds out whether this program can offer a module. What is there several times counts each time, because each place gets a table and
/// names of its own.
struct Check {
    /// Of the library. None in v1.
    types: &'static [ObjectType],
    functions_and_modules: usize,
    name_bytes: usize,
    from_neoc: Vec<NeocFunction>,
}

impl Check {
    /// Counts the module of the library, and each module then what is in it.
    fn new(types: &'static [ObjectType]) -> Self {
        Self {
            types,
            functions_and_modules: 1,
            name_bytes: 0,
            from_neoc: Vec::new(),
        }
    }

    /// Counts functions, modules, and types of objects.
    fn count(&mut self, more: usize) -> Result<(), String> {
        self.functions_and_modules = self.functions_and_modules.saturating_add(more);
        if self.functions_and_modules > MOST_FUNCTIONS_AND_MODULES {
            return Err(format!(
                "it has more than {MOST_FUNCTIONS_AND_MODULES} functions and modules"
            ));
        }
        Ok(())
    }

    /// `depth` counts this module and those around it.
    ///
    /// # Safety
    /// The module must be as [`NativeModule::new`] asks for it.
    unsafe fn module<M: Table>(&mut self, module: &'static M, depth: usize) -> Result<(), String> {
        if depth > DEEPEST_MODULE {
            return Err(format!(
                "it has more than {DEEPEST_MODULE} modules in each other"
            ));
        }
        // SAFETY: as above.
        unsafe {
            let (functions, modules) = (module.functions().items(), module.modules().items());
            self.count(functions.len().saturating_add(modules.len()))?;
            for function in functions {
                self.function(function, false)?;
            }
            for inner in modules {
                self.name(inner.name())?;
                self.module(inner, depth + 1)?;
            }
        }
        Ok(())
    }

    /// Returns the name.
    ///
    /// # Safety
    /// As for [`Self::module`].
    unsafe fn function<F: Callee>(
        &mut self,
        function: &'static F,
        is_method: bool,
    ) -> Result<&'static str, String> {
        // SAFETY: as above.
        let name = unsafe { self.name(function.name())? };
        if function.parameters().len() > MAX_PARAMETERS {
            return Err(format!(
                "'{name}' takes more than {MAX_PARAMETERS} arguments"
            ));
        }
        let result = function.result();
        let mut values = function.parameters().chain([result]);
        let flags = function.flags();
        let is_known = function.parameters().all(|parameter| {
            is_argument(parameter.kind) || F::CAN_HAVE_OBJECTS && is_held(parameter.kind)
        }) && (is_result(function)
            || F::CAN_HAVE_OBJECTS && is_object_result(result.kind))
            // For other kinds, a newer interface could give the number a meaning.
            && values.all(|value| value.object == 0 || has_type(value.kind))
            && flags & !F::KNOWN_FLAGS == 0
            // Only a call on another thread can be dropped while it runs.
            && (flags & flag::CAN_ASK == 0 || flags & flag::ON_THREAD != 0);
        if !is_known {
            return Err(needs_newer_version(name));
        }
        if flags & flag::FROM_NEOC != 0 {
            // It has only its name, and one that this program knows.
            let has_only_name = flags == flag::FROM_NEOC
                && function.parameters().len() == 0
                && result.kind == kind::NOTHING
                && result.object == 0;
            let Some(wanted) = NeocFunction::from_name(name).filter(|_| has_only_name) else {
                return Err(needs_newer_version(name));
            };
            if !self.from_neoc.contains(&wanted) {
                self.from_neoc.push(wanted);
            }
        }
        let of_loop = flags & LOOP_FLAGS;
        if of_loop != 0 && !is_method {
            return Err(format!(
                "'{name}' is not a method, so it can neither start a loop nor give its next entry"
            ));
        }
        if of_loop != 0 && flags.count_ones() > 1 {
            return Err(format!("'{name}' has flags that do not go together"));
        }
        let mut objects = object_values(function).peekable();
        let can_get_object = objects.peek().is_some() || takes_anything(function);
        if can_get_object && function.flags() & flag::ON_THREAD != 0 {
            return Err(format!(
                "'{name}' is to run on another thread with an object, but objects stay on the thread of the script"
            ));
        }
        if objects.any(|value| value.object as usize >= self.types.len()) {
            return Err(format!(
                "'{name}' has an object of a type that its module does not have"
            ));
        }
        // Only the loop has its iterator, or else it could outlive the object that it points into.
        let is_hidden = |value: Signature| {
            // SAFETY: as above, and the place was checked just now.
            has_type(value.kind) && unsafe { is_iterator(&self.types[value.object as usize]) }
        };
        let own = usize::from(of_loop == flag::NEXT);
        // SAFETY: as above, and `is_result` has passed the result.
        let mut listed = unsafe { function.listed() };
        if function.parameters().skip(own).any(is_hidden)
            || listed.any(is_hidden)
            || of_loop != flag::STARTS_LOOP && is_hidden(result)
        {
            return Err(format!(
                "'{name}' has the iterator of a loop, which only that loop can have"
            ));
        }
        Ok(name)
    }

    /// # Safety
    /// As for [`Self::module`].
    unsafe fn types(&mut self) -> Result<(), String> {
        let types = self.types;
        self.count(types.len())?;
        for (of, place) in types.iter().zip(0..) {
            // SAFETY: as above.
            unsafe {
                let name = self.name(&of.name)?;
                if of.flags != 0 {
                    return Err(needs_newer_version(name));
                }
                let methods = of.methods.items();
                self.count(methods.len())?;
                let mut starts_loop = false;
                for method in methods {
                    let method_name = self.function(method, true)?;
                    // What neoc offers takes no object.
                    if method.flags() & flag::FROM_NEOC != 0 {
                        return Err(needs_newer_version(method_name));
                    }
                    let first = method.parameters().next();
                    if !first.is_some_and(|it| is_object_argument(it.kind) && it.object == place) {
                        return Err(format!(
                            "the method '{method_name}' of '{name}' does not take its object first"
                        ));
                    }
                    let problem = match method.flags & LOOP_FLAGS {
                        flag::STARTS_LOOP if mem::replace(&mut starts_loop, true) => {
                            "starts a loop, which another method of its type does already"
                        }
                        flag::STARTS_LOOP if !self.starts_as_a_loop_does(method) => {
                            "starts a loop, so it must take only its object, to read it, and return an iterator"
                        }
                        flag::NEXT if methods.len() > 1 => {
                            "gives the next entry of a loop, so it must be the only method of its type"
                        }
                        flag::NEXT if !takes_only(method, kind::OBJECT_TO_CHANGE) => {
                            "gives the next entry of a loop, so it must take only its object, to change it"
                        }
                        // Luau ends a loop at `nil`.
                        flag::NEXT if !kind::can_be_entry(method.result.kind) => {
                            "gives the next entry of a loop, so its result must be 3 values at most, and the first cannot be `nil`"
                        }
                        _ => continue,
                    };
                    return Err(format!("the method '{method_name}' of '{name}' {problem}"));
                }
            }
        }
        Ok(())
    }

    /// The method must have passed [`Self::function`].
    ///
    /// # Safety
    /// As for [`Self::module`].
    unsafe fn starts_as_a_loop_does(&self, method: &'static v2::Function) -> bool {
        let result = method.result;
        // SAFETY: as above, and `function` has checked the place of the type.
        takes_only(method, kind::OBJECT)
            && result.kind == kind::OBJECT
            && unsafe { is_iterator(&self.types[result.object as usize]) }
    }

    /// # Safety
    /// The text must be there for as long as the process runs.
    unsafe fn name(&mut self, text: &Text) -> Result<&'static str, String> {
        // SAFETY: as above.
        let name = unsafe { text.items() };
        self.name_bytes = self.name_bytes.saturating_add(name.len());
        if self.name_bytes > MOST_NAME_BYTES {
            return Err(format!(
                "its names have more than {MOST_NAME_BYTES} bytes together"
            ));
        }
        match str::from_utf8(name) {
            Ok(name) if !name.contains('\0') => Ok(name),
            _ => Err("a name in it is not UTF-8 or has a zero byte".into()),
        }
    }
}

/// Whether the method has one parameter, of this kind.
fn takes_only(method: &'static v2::Function, kind: u32) -> bool {
    let mut parameters = method.parameters();
    parameters.len() == 1 && parameters.all(|parameter| parameter.kind == kind)
}

/// The parameters, the result and the listed values that are objects. The result of the function must have passed `is_result` or
/// be an object.
fn object_values<F: Callee>(function: &'static F) -> impl Iterator<Item = Signature> {
    // SAFETY: as above, so as many are there as the kind says.
    let listed = unsafe { function.listed() };
    let values = function
        .parameters()
        .chain([function.result()])
        .chain(listed);
    values.filter(|value| has_type(value.kind))
}

/// Whether a parameter is an `ANYTHING`, which can be an object.
fn takes_anything<F: Callee>(function: &'static F) -> bool {
    let mut parameters = function.parameters();
    parameters.any(|parameter| parameter.kind == kind::ANYTHING)
}

fn offer_of(offers: &[NativeOffer], function: NeocFunction) -> Option<&NativeOffer> {
    offers.iter().find(|offer| offer.function == function)
}

fn needs_newer_version(name: &str) -> String {
    format!("'{name}' needs a newer version of neoc")
}

/// `library` is what functions of a library with objects need to find its types.
///
/// # Safety
/// `l` must be running a protected call, and `module` must have passed [`Check`].
unsafe fn push<M: Table>(l: *mut lua_State, module: &'static M, library: Option<*const c_void>) {
    // SAFETY: as above. Luau copies the names. Each level leaves its table on the stack.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules inside modules".as_ptr());
        let functions = module.functions().items();
        lua_createtable(l, 0, functions.len().try_into().unwrap_or(0));
        set_functions(l, functions, library);
        for inner in module.modules().items() {
            push(l, inner, library);
            lua_setfield(l, -2, c_text(inner.name()).as_ptr());
        }
        lua_setreadonly(l, -1, 1);
    }
}

/// Puts the functions into the table on top of `l`.
///
/// # Safety
/// As for [`push`], with a table on top, and room for a few values.
unsafe fn set_functions<F: Callee>(
    l: *mut lua_State,
    functions: &'static [F],
    library: Option<*const c_void>,
) {
    // SAFETY: as above. Luau copies the names.
    unsafe {
        if functions.iter().any(gives_integer_types) {
            add_types(l);
        }
        for function in functions {
            // A loop calls it, not a script.
            if function.flags() & LOOP_FLAGS != 0 {
                continue;
            }
            let name = c_text(function.name());
            if function.flags() & flag::FROM_NEOC != 0 {
                let offers = with_tasks(l, |tasks| tasks.native_offers);
                let wanted = name.to_str().ok().and_then(NeocFunction::from_name);
                let offer = wanted.and_then(|wanted| offer_of(offers, wanted));
                let offer = offer.expect("`expect_offered` has found it");
                set_function(l, -2, &name, offer.native);
                continue;
            }
            let data = (&raw const *function).cast();
            // Chosen here, so that a call without objects does not pay for them.
            let native = if function.flags() & flag::ON_THREAD != 0 {
                async_c_function(call_on_thread::<F>)
            } else if object_values(function).next().is_none() && !takes_anything(function) {
                c_function(call::<F, ()>)
            } else {
                c_function(call::<F, Held<'static>>)
            };
            let data = [data, library.unwrap_or(ptr::null())];
            let count = 1 + usize::from(library.is_some());
            set_function_with_data(l, -2, &name, &data[..count], native);
        }
    }
}

/// # Safety
/// The name must have passed [`Check`].
unsafe fn c_text(name: &Text) -> CString {
    // SAFETY: as above, so there is no zero in it.
    unsafe { CString::from_vec_unchecked(name.items().to_vec()) }
}

/// What native functions are in Luau, but for those of [`call_on_thread`].
fn call<F: Callee, H: Holding>(state: State<'_>) -> state::Returned<'_> {
    let function: &'static F = called_function(&state);
    // Values in the library can have grown since the last time. Before the arguments are read, so that a collection finds
    // no object in use by this call.
    if <H::During<'_> as Objects>::CAN_HOLD {
        state.collect_if_due();
    }
    let answer = Arguments::<H::During<'_>>::read(&state, function).pass_to(function);
    // SAFETY: the function has returned this, and it is there until `answer` is dropped.
    unsafe { give_or_raise::<F, H::During<'_>>(state, function, &answer.returned, F::types) }
}

/// How many calls run on other threads at the same time, for all VMs of the process together. More calls wait until one is free.
const MOST_THREADS: usize = if cfg!(test) { 16 } else { 512 };

/// Calls of a script that has ended can still have some.
static FREE_THREADS: Semaphore = Semaphore::const_new(MOST_THREADS);

/// So many of the threads for native functions, for VMs that belong together, such as those of one app on a server. There are also never more
/// answers than this that wait for their scripts. See [`Vm::share_threads`].
#[derive(Clone)]
pub struct SharedThreads(Arc<Semaphore>);

impl SharedThreads {
    pub fn new(count: usize) -> Self {
        Self(Arc::new(Semaphore::new(count)))
    }
}

/// Has the threads. With one for each VM, a script could take all that the system has by making more VMs.
static THREADS: LazyLock<io::Result<Runtime>> = LazyLock::new(|| {
    Builder::new_current_thread()
        .max_blocking_threads(MOST_THREADS)
        // A function has as much there as on the thread of the script.
        .thread_stack_size(Vm::STACK_SIZE)
        .build()
});

/// What native functions with [`flag::ON_THREAD`] are in Luau.
fn call_on_thread<F: Callee>(state: &State<'_>) -> Call {
    // Luau raises this too, but only once the call has been given away. It would run then, and the next call that waits could get its result.
    // SAFETY: the call is running.
    if unsafe { lua_isyieldable(state.as_raw()) } == 0 {
        state.raise("attempt to yield across metamethod/C-call boundary");
    }
    let function: &'static F = called_function(state);
    let arguments = OwnArguments::read(state, function);
    // SAFETY: the call is running, and a clone neither raises an error nor runs a script.
    let shared = unsafe { with_tasks(state.as_raw(), |tasks| tasks.shared_threads.clone()) };
    Box::pin(async move {
        // The runtime panics if it can start no thread at all, and a script would wait for a call that panics for ever.
        let result = catch_panic(async move {
            // First, so that a call that waits for one of these holds up no other VM.
            let shared = match shared {
                Some(SharedThreads(threads)) => Some(Arc::new(threads.acquire_owned().await.ok()?)),
                None => None,
            };
            let thread = (FREE_THREADS.acquire().await.ok()?, shared.clone());
            let threads = THREADS.as_ref().ok()?.handle();
            let call = CanceledWithCall::start(threads, function, arguments, thread);
            Some((call.await.ok()??, shared))
        });
        let result = result.await;
        let finish: Finish = Box::new(move |state| match result {
            // SAFETY: as in `call`.
            // Only now can another call have the shared thread. Or else answers could pile up while the script does something else.
            Ok(Some((answer, _shared))) => unsafe {
                give_or_raise::<F, ()>(state, function, &answer.returned, F::types)
            },
            // It neither panics nor is canceled while the script waits, so there was no thread for it.
            _ => raise_panic_message(&state, "the system gave no thread for this call"),
        });
        finish
    })
}

/// What a call on another thread and the thread that runs it have together.
struct Shared {
    /// Whether `neoc` has dropped the call. A function with [`flag::CAN_ASK`] reads it. It changes only while `not_started` is locked.
    waiting: interface::Waiting,
    /// The arguments of the call. The thread that runs the function takes them, or the end of the call takes them back. A canceled task
    /// of tokio would keep them until a thread is free.
    not_started: Mutex<Option<OwnArguments>>,
}

/// If the script ends before the function has started, it is not called any more. One that runs already goes on, and can ask whether
/// this has been dropped.
struct CanceledWithCall {
    shared: Arc<Shared>,
    task: JoinHandle<Option<Answer<OwnArguments>>>,
}

impl CanceledWithCall {
    fn start(
        threads: &Handle,
        function: &'static impl Callee,
        arguments: OwnArguments,
        // Dropped when the function has returned.
        thread: impl Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            waiting: interface::Waiting {
                is_over: AtomicU32::new(0),
            },
            not_started: Mutex::new(Some(arguments)),
        });
        let of_thread = shared.clone();
        let task = threads.spawn_blocking(move || {
            // Until the function returns, also if the script has ended before that. A canceled call has it until tokio is done with this
            // task, or a script could make more and more of them.
            let _thread = thread;
            let arguments = of_thread.not_started().take()?;
            Some(arguments.pass_to(function, &of_thread.waiting))
        });
        Self { shared, task }
    }
}

impl Shared {
    fn not_started(&self) -> MutexGuard<'_, Option<OwnArguments>> {
        // Nothing panics while it is locked.
        self.not_started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Says that nobody waits any more, and gives back the arguments of a function that has not started. Both in one lock, so that none
    /// starts after it was said.
    fn cancel(&self) -> Option<OwnArguments> {
        let mut not_started = self.not_started();
        self.waiting.is_over.store(1, Ordering::Release);
        not_started.take()
    }
}

impl Future for CanceledWithCall {
    type Output = Result<Option<Answer<OwnArguments>>, JoinError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.task).poll(context)
    }
}

impl Drop for CanceledWithCall {
    fn drop(&mut self) {
        // Also after the function has returned, when nobody asks.
        drop(self.shared.cancel());
    }
}

fn called_function<F: Callee>(state: &State<'_>) -> &'static F {
    // SAFETY: `push` gave the function this data, a `F` that has passed `Check` and is there forever.
    unsafe { &*state.data(0).cast() }
}

struct Arguments<O = ()> {
    payloads: [Payload; MAX_PARAMETERS],
    /// Has what the payloads point to, unless that is Luau's or an object.
    _kept: KeptData,
    /// Keeps the objects that the payloads point to from other use.
    _objects: O,
}

impl Arguments {
    /// For the methods of a loop, which take one object and nothing else.
    fn of_object(object: *mut c_void) -> Self {
        let mut payloads = [Payload { unsigned: 0 }; MAX_PARAMETERS];
        payloads[0] = Payload { object };
        Self {
            payloads,
            _kept: KeptData::default(),
            _objects: (),
        }
    }
}

impl<O> Arguments<O> {
    /// Raises an error in the script if it passed something else than the function takes. What the function takes for itself is gone from here
    /// on, so it must be called with these.
    fn read<'call, F: Callee>(state: &State<'call>, function: &'static F) -> Self
    where
        O: Objects<'call>,
    {
        let mut copies = Copies::new(usize::MAX);
        let mut objects = O::default();
        let payloads = read_payloads(state, function, &mut copies, &mut objects, |_, text| {
            Ok(text)
        });
        let payloads = match payloads {
            Ok(payloads) => payloads,
            Err(NoRoom::Memory) => state.raise(NO_MEMORY),
            Err(NoRoom::Limit) => unreachable!("nobody has as much as there is room for"),
        };
        // Finishing can allocate, so it comes before anything is marked as gone.
        let kept = copies.finish().0;
        objects.take(state);
        Self {
            payloads,
            _kept: kept,
            _objects: objects,
        }
    }

    /// Calls the function, which must be the one that these were read for.
    fn pass_to(self, function: &impl Callee) -> Answer<Self> {
        Answer {
            returned: self.returned_by(function),
            _arguments: self,
        }
    }

    /// The result can point into these.
    fn returned_by(&self, function: &impl Callee) -> Returned {
        let mut returned = nothing();
        // SAFETY: the arguments are of the kinds that the function asks for.
        unsafe { (function.call())(self.payloads.as_ptr(), &mut returned) };
        returned
    }

    /// As [`Self::returned_by`], for a function with [`flag::CAN_ASK`].
    ///
    /// # Safety
    /// The function must have that flag.
    unsafe fn returned_by_asking(
        &self,
        function: &impl Callee,
        waiting: &interface::Waiting,
    ) -> Returned {
        let mut returned = nothing();
        // SAFETY: the flag says that this is what `call` is. The rest is as above.
        unsafe {
            let call = mem::transmute::<interface::Call, CallThatCanAsk>(function.call());
            call(waiting, self.payloads.as_ptr(), &mut returned);
        }
        returned
    }
}

/// What a function gets to fill in.
fn nothing() -> Returned {
    Returned {
        kind: kind::NOTHING,
        payload: Payload { unsigned: 0 },
        free: None,
        owner: std::ptr::null_mut::<c_void>(),
    }
}

/// Raises an error in the script if it passed something else than the function takes. `keep` gets each text, which is Luau's.
fn read_payloads<'call, F: Callee, O: Objects<'call>>(
    state: &State<'call>,
    function: &'static F,
    copies: &mut Copies,
    objects: &mut O,
    keep: impl Fn(&mut Copies, Text) -> Result<Text, NoRoom>,
) -> Result<[Payload; MAX_PARAMETERS], NoRoom> {
    let mut payloads = [Payload { unsigned: 0 }; MAX_PARAMETERS];
    for ((payload, parameter), index) in payloads.iter_mut().zip(function.parameters()).zip(1..) {
        if O::CAN_HOLD && is_held(parameter.kind) {
            *payload = objects.read(state, index, parameter, F::types(state));
            continue;
        }
        *payload = read(state, index, parameter.kind, copies, &keep)?;
        if matches!(parameter.kind, kind::TEXT | kind::BYTES) {
            // SAFETY: the kind says that it is a text.
            payload.text = keep(copies, unsafe { payload.text })?;
        }
    }
    Ok(payloads)
}

/// Arguments that point to nothing of Luau's, for a call that can go on when Luau no longer has the texts.
struct OwnArguments {
    arguments: Arguments,
    /// Luau does not count the copies, so a script could fill all memory with calls that wait.
    _held: HeldByCall,
}

// SAFETY: the pointers lead to what the arguments have kept, which moves with them.
unsafe impl Send for OwnArguments {}

impl OwnArguments {
    /// Raises an error in the script if it passed something else than the function takes, or if there is no room for the copies, also
    /// without garbage.
    fn read(state: &State<'_>, function: &'static impl Callee) -> Self {
        let l = state.as_raw();
        // SAFETY: the call is running.
        unsafe {
            Self::read_if_room(state, function)
                .or_else(|_| {
                    collect(l);
                    Self::read_if_room(state, function)
                })
                .unwrap_or_else(|why| match why {
                    NoRoom::Limit => state.raise(no_room_for_call(l)),
                    NoRoom::Memory => state.raise(NO_MEMORY),
                })
        }
    }

    fn read_if_room(state: &State<'_>, function: &'static impl Callee) -> Result<Self, NoRoom> {
        let l = state.as_raw();
        // SAFETY: the call is running.
        let mut copies = Copies::new(unsafe { room_for_call(l) });
        copies.add(size_of::<Self>())?;
        // A function on another thread has no objects.
        let payloads = read_payloads(state, function, &mut copies, &mut (), |copies, text| {
            // SAFETY: Luau still has it.
            copies.text(unsafe { text.items() })
        })?;
        let (kept, bytes) = copies.finish();
        // Reading can take memory of Luau, for its stack.
        // SAFETY: the call is running.
        if bytes > unsafe { room_for_call(l) } {
            return Err(NoRoom::Limit);
        }
        Ok(Self {
            arguments: Arguments {
                payloads,
                _kept: kept,
                _objects: (),
            },
            // SAFETY: the call is running.
            _held: unsafe { hold_for_call(l, bytes) },
        })
    }

    /// As [`Arguments::pass_to`]. A function with [`flag::CAN_ASK`] gets `waiting` too.
    fn pass_to(self, function: &impl Callee, waiting: &interface::Waiting) -> Answer<Self> {
        let returned = if function.flags() & flag::CAN_ASK == 0 {
            self.arguments.returned_by(function)
        } else {
            // SAFETY: it has the flag.
            unsafe { self.arguments.returned_by_asking(function, waiting) }
        };
        Answer {
            returned,
            _arguments: self,
        }
    }
}

/// What a function has returned. Gives it back when it is dropped, also when Luau raises an error meanwhile.
struct Answer<A> {
    returned: Returned,
    /// The result can point into these.
    _arguments: A,
}

// SAFETY: `flag::ON_THREAD` allows it for what the function has returned.
unsafe impl Send for Answer<OwnArguments> {}

impl<A> Drop for Answer<A> {
    fn drop(&mut self) {
        if let Some(free) = self.returned.free {
            // SAFETY: this is the only call, and the payload is not used after it.
            unsafe { free(self.returned.owner) };
        }
    }
}

/// `types` finds those of the library. It is only asked for a result that can have an object.
///
/// # Safety
/// `returned` must be what this function has returned, and must stay there during the call.
unsafe fn give_or_raise<'call, F: Callee, O: Objects<'call>>(
    state: State<'call>,
    function: &'static F,
    returned: &Returned,
    types: impl FnOnce(&State<'call>) -> &'static [ObjectType],
) -> state::Returned<'call> {
    let payload = &returned.payload;
    // SAFETY: as above. The kind says which field it is.
    unsafe {
        match returned.kind {
            kind::ERROR => {
                let fields = payload.map.items();
                let (code, message) = (text_field(fields, "code"), text_field(fields, "message"));
                state.raise_with_fields(code, message, |l| data::add_fields(l, fields))
            }
            kind::PANIC => state.raise(format_args!(
                "{}: {}",
                state.function_name(),
                utf8(&payload.text)
            )),
            kind if kind != function.result().kind => {
                // All of several results are missing together.
                let declared = function.result().kind;
                if kind == kind::NOTHING && declared & kind::ALL_CAN_BE_MISSING != 0 {
                    state.return_nil()
                } else {
                    refuse_result(&state)
                }
            }
            kind::OPTIONAL_OBJECT if O::CAN_HOLD && payload.object.is_null() => state.return_nil(),
            kind::OBJECT | kind::OPTIONAL_OBJECT if O::CAN_HOLD => {
                let of = &types(&state)[function.result().object as usize];
                objects::give(state, of, payload.object)
            }
            // Some of the values can be objects.
            kind if O::CAN_HOLD && kind & kind::LISTED != 0 => {
                let types = types(&state);
                objects::give_several(state, function, types, payload.several)
            }
            kind => give(state, function, kind, payload),
        }
    }
}

#[cold]
fn refuse_result(state: &State<'_>) -> ! {
    let name = state.function_name();
    state.raise(format_args!("'{name}' did not return what its module says"))
}

/// Empty if there is no such text.
///
/// # Safety
/// The fields must come from a module, and be there for `'a`.
unsafe fn text_field<'a>(fields: &[NamedData], name: &str) -> &'a str {
    // SAFETY: as above.
    unsafe {
        let mut fields = fields.iter();
        let field = fields.find(|field| field.name.items() == name.as_bytes());
        let field = field.filter(|field| field.value.kind == kind::TEXT);
        field.map_or("", |field| utf8(&field.value.payload.text))
    }
}

/// # Safety
/// The text must come from a module, be of a kind that is UTF-8, and be there for `'a`.
unsafe fn utf8<'a>(text: &Text) -> &'a str {
    // SAFETY: as above.
    unsafe { str::from_utf8_unchecked(text.items()) }
}
