//! Modules of libraries that were built apart from this program, as [`neoc_module::interface`] says.

use std::{
    ffi::{CString, c_int, c_void},
    ptr,
};

pub(crate) mod data;
mod object;
#[cfg(test)]
mod tests;

use luau_sys::*;
use neoc_module::{
    KeptData,
    interface::{
        DEEPEST_MODULE, Function, Library, List, MAX_PARAMETERS, Module, NamedData, ObjectType,
        Payload, Returned, Text, Type, kind,
    },
};

use crate::{
    integer::add_types,
    state::{self, State, c_function, set_function_with_data},
    typed::{Argument, Value},
};

use object::Held;
pub(crate) use object::{Stored, prepare, push as push_object, stored};

/// All kinds of values: what each is in Rust, and how a payload has it. Everything about the kinds of arguments and results is
/// made from this one list, but for `DATA`, which the macro handles itself, for `ERROR` and `PANIC`, which only `give_or_raise`
/// handles, and for the kinds of objects, which need their type. What can be inside of `DATA` is in `data.rs`.
macro_rules! kinds {
    (
        arguments { $($KIND:ident, $Type:ty, $to_payload:expr, $from_payload:expr;)* }
        results { $($KIND_OF_RESULT:ident, $Result:ty, $from_result:expr;)* }
    ) => {
        fn is_argument(kind: u32) -> bool {
            matches!(kind, kind::DATA $(| kind::$KIND)*)
        }

        fn is_result(kind: u32) -> bool {
            is_argument(kind) || matches!(kind, $(kind::$KIND_OF_RESULT)|*)
        }

        /// Whether the VM must know the types of integers for this result.
        fn needs_integer_types(kind: u32) -> bool {
            match kind {
                $(kind::$KIND => <$Type as Value>::NEEDS_INTEGER_TYPES,)*
                _ => false,
            }
        }

        /// Raises an error in the script if it passed something else.
        fn read(state: &State<'_>, argument: c_int, kind: u32, kept: &mut KeptData) -> Payload {
            match kind {
                kind::DATA => data::read(state, argument, kept),
                $(kind::$KIND => {
                    // What this points to is Luau's, and not in `held`.
                    let mut held = <$Type as Argument>::hold(state, argument);
                    $to_payload(<$Type as Argument>::lend(&mut held))
                },)*
                _ => unreachable!("`check` refuses what is not in the list"),
            }
        }

        /// # Safety
        /// The payload must be of this kind, and what it points to must stay there during the call.
        unsafe fn give<'call>(
            state: State<'call>,
            kind: u32,
            payload: &Payload,
        ) -> state::Returned<'call> {
            // SAFETY: as above.
            unsafe {
                match kind {
                    kind::DATA => data::give(state, &*payload.data),
                    $(kind::$KIND => <$Type as Value>::give($from_payload(payload), state),)*
                    $(kind::$KIND_OF_RESULT => <$Result as Value>::give($from_result(payload), state),)*
                    _ => unreachable!("`check` refuses what is not in the list"),
                }
            }
        }
    };
}

kinds! {
    arguments {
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
    results {
        NOTHING, (), |_: &Payload| ();
        LIST_OF_TEXT, Vec<String>, |payload: &Payload| texts(payload, |text| utf8(text).to_owned());
        LIST_OF_BYTES, Vec<Vec<u8>>, |payload: &Payload| texts(payload, |text| text.items().to_vec());
    }
}

/// The functions of a library that is loaded into this process.
pub struct NativeModule(&'static Library);

impl NativeModule {
    /// Returns an error if there is no library, if a name in it is not UTF-8 or has a zero byte, if a function takes too many
    /// arguments or is in too many modules, or if this
    /// program is too old for it.
    ///
    /// # Safety
    /// The library must come from an [`Entry`](neoc_module::interface::Entry) that keeps every promise of the
    /// interface, and is never unloaded.
    pub unsafe fn new(library: *const Library) -> Result<Self, String> {
        // SAFETY: as above.
        unsafe {
            let library = library.as_ref().ok_or("it could not make its module")?;
            let types = library.types.items();
            for of in types {
                let name = name_of(&of.name)?;
                if of.flags != 0 {
                    return Err(needs_newer(name));
                }
                check_functions(&of.methods, types)?;
            }
            check(&library.module, types, 1)?;
            Ok(Self(library))
        }
    }

    /// Leaves a table with the functions on top of `l`.
    ///
    /// # Safety
    /// `l` must be running a protected call.
    pub(crate) unsafe fn push(self, l: *mut lua_State) {
        // SAFETY: as above, and `new` has checked the library.
        unsafe {
            for of in self.0.types.items() {
                object::add_type(l, of);
            }
            push(l, &self.0.module);
        }
    }
}

/// `depth` counts this module and those around it.
///
/// # Safety
/// The module must be as [`NativeModule::new`] asks for it.
unsafe fn check(module: &Module, types: &[ObjectType], depth: usize) -> Result<(), String> {
    if depth > DEEPEST_MODULE {
        return Err(format!(
            "it has more than {DEEPEST_MODULE} modules in each other"
        ));
    }
    // SAFETY: as above.
    unsafe {
        check_functions(&module.functions, types)?;
        for inner in module.modules.items() {
            name_of(&inner.name)?;
            check(inner, types, depth + 1)?;
        }
    }
    Ok(())
}

/// # Safety
/// As for [`check`].
unsafe fn check_functions(functions: &List<Function>, types: &[ObjectType]) -> Result<(), String> {
    // SAFETY: as above.
    for function in unsafe { functions.items() } {
        // SAFETY: as above.
        let (name, parameters) = unsafe { (name_of(&function.name)?, function.parameters.items()) };
        if parameters.len() > MAX_PARAMETERS {
            return Err(format!(
                "'{name}' takes more than {MAX_PARAMETERS} arguments"
            ));
        }
        let is_known = |of: &Type, is_plain: fn(u32) -> bool| {
            is_plain(of.kind)
                || is_object(of.kind) && types.iter().any(|known| ptr::eq(known, of.object))
        };
        let result = &function.result;
        let is_borrowed = is_object(result.kind) && result.kind != kind::OBJECT;
        if is_borrowed
            || !is_known(result, is_result)
            || !parameters.iter().all(|of| is_known(of, is_argument))
            || function.flags != 0
        {
            return Err(needs_newer(name));
        }
    }
    Ok(())
}

fn needs_newer(name: &str) -> String {
    format!("'{name}' needs a newer version of neoc")
}

fn is_object(kind: u32) -> bool {
    matches!(
        kind,
        kind::OBJECT | kind::OBJECT_TO_READ | kind::OBJECT_TO_CHANGE
    )
}

/// # Safety
/// The text must be there for as long as the process runs.
unsafe fn name_of(text: &Text) -> Result<&'static str, String> {
    // SAFETY: as above.
    match str::from_utf8(unsafe { text.items() }) {
        Ok(name) if !name.contains('\0') => Ok(name),
        _ => Err("a name in it is not UTF-8 or has a zero byte".into()),
    }
}

/// # Safety
/// `l` must be running a protected call, and `module` must have passed [`check`].
unsafe fn push(l: *mut lua_State, module: &'static Module) {
    // SAFETY: as above. Luau copies the names. Each level leaves its table on the stack.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules inside modules".as_ptr());
        push_functions(l, &module.functions);
        for inner in module.modules.items() {
            push(l, inner);
            lua_setfield(l, -2, c_text(&inner.name).as_ptr());
        }
        lua_setreadonly(l, -1, 1);
    }
}

/// Leaves a table with the functions on the stack.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values, and the functions must have passed [`check_functions`].
unsafe fn push_functions(l: *mut lua_State, functions: &'static List<Function>) {
    // SAFETY: as above. Luau copies the names.
    unsafe {
        let functions = functions.items();
        if functions
            .iter()
            .any(|function| needs_integer_types(function.result.kind))
        {
            add_types(l);
        }
        lua_createtable(l, 0, functions.len().try_into().unwrap_or(0));
        for function in functions {
            let takes_object = |of: &Type| is_object(of.kind);
            let c_function = if function.parameters.items().iter().any(takes_object) {
                c_function(call_with_objects)
            } else {
                c_function(call)
            };
            let data = (&raw const *function).cast();
            set_function_with_data(l, -2, &c_text(&function.name), data, c_function);
        }
    }
}

/// # Safety
/// The name must have passed [`check`].
unsafe fn c_text(name: &Text) -> CString {
    // SAFETY: as above, so there is no zero in it.
    unsafe { CString::from_vec_unchecked(name.items().to_vec()) }
}

/// What a native function is in Luau, if it takes no objects.
fn call(state: State<'_>) -> state::Returned<'_> {
    let (function, parameters) = function_of(&state);
    let mut kept = KeptData::default();
    let mut arguments = [Payload { unsigned: 0 }; MAX_PARAMETERS];
    read_all(&state, parameters, &mut arguments, &mut kept);
    // SAFETY: the arguments are of the kinds that the function asks for. Until this call ends, Luau keeps the
    // arguments themselves, and `kept` has all of plain data.
    unsafe { call_with(state, function, &arguments) }
}

fn call_with_objects(state: State<'_>) -> state::Returned<'_> {
    let (function, parameters) = function_of(&state);
    let mut kept = KeptData::default();
    let mut arguments = [Payload { unsigned: 0 }; MAX_PARAMETERS];
    let mut objects = [const { None }; MAX_PARAMETERS];
    for ((held, of), index) in objects.iter_mut().zip(parameters).zip(1..) {
        if is_object(of.kind) {
            // SAFETY: `check` has seen that it leads to a type of the library, which is there forever.
            *held = Some(Held::new(&state, index, of.kind, unsafe { &*of.object }));
        }
    }
    read_all(&state, parameters, &mut arguments, &mut kept);
    for (payload, held) in arguments.iter_mut().zip(&mut objects) {
        if let Some(held) = held {
            payload.object = held.lend(&state);
        }
    }
    // SAFETY: as in `call`. The objects are held until this returns, unless the function has them now.
    unsafe { call_with(state, function, &arguments) }
}

/// Reads all arguments but the objects.
fn read_all(
    state: &State<'_>,
    parameters: &[Type],
    arguments: &mut [Payload; MAX_PARAMETERS],
    kept: &mut KeptData,
) {
    for ((payload, of), index) in arguments.iter_mut().zip(parameters).zip(1..) {
        if !is_object(of.kind) {
            *payload = read(state, index, of.kind, kept);
        }
    }
}

fn function_of(state: &State<'_>) -> (&'static Function, &'static [Type]) {
    // SAFETY: `push_functions` gave the function this data, which has passed `check` and is there forever.
    unsafe {
        let function = &*state.data().cast::<Function>();
        (function, function.parameters.items())
    }
}

/// # Safety
/// The arguments must be what the function asks for, and stay there during the call.
unsafe fn call_with<'call>(
    state: State<'call>,
    function: &'static Function,
    arguments: &[Payload; MAX_PARAMETERS],
) -> state::Returned<'call> {
    /// Gives back what the module has made for its result, also when Luau raises an error meanwhile.
    struct FreedLater(Returned);

    impl Drop for FreedLater {
        fn drop(&mut self) {
            if let Some(free) = self.0.free {
                // SAFETY: this is the only call, and the payload is not used after it.
                unsafe { free(self.0.owner) };
            }
        }
    }

    let mut result = FreedLater(Returned {
        kind: kind::NOTHING,
        payload: Payload { unsigned: 0 },
        free: None,
        owner: ptr::null_mut::<c_void>(),
    });
    // SAFETY: as above.
    unsafe { (function.call)(arguments.as_ptr(), &mut result.0) };
    // SAFETY: the module says which kind the payload is, and it is there until `result` is dropped.
    unsafe { give_or_raise(state, function, &result.0) }
}

/// # Safety
/// `returned` must be what this function has returned, and must stay there during the call.
unsafe fn give_or_raise<'call>(
    state: State<'call>,
    function: &'static Function,
    returned: &Returned,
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
            kind::PANIC => state.raise(&format!(
                "{}: {}",
                state.function_name(),
                utf8(&payload.text)
            )),
            kind::OBJECT if function.result.kind == kind::OBJECT => {
                state.return_native_object(&*function.result.object, payload.object)
            }
            kind if kind == function.result.kind => give(state, kind, payload),
            _ => {
                let name = state.function_name();
                state.raise(&format!("'{name}' did not return what its module says"))
            }
        }
    }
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
/// The payload must be a list of texts that are there now.
unsafe fn texts<T>(payload: &Payload, copy: impl Fn(&Text) -> T) -> Vec<T> {
    // SAFETY: as above.
    unsafe { payload.texts.items() }.iter().map(copy).collect()
}

/// # Safety
/// The text must come from a module, be of a kind that is UTF-8, and be there for `'a`.
unsafe fn utf8<'a>(text: &Text) -> &'a str {
    // SAFETY: as above.
    unsafe { str::from_utf8_unchecked(text.items()) }
}
