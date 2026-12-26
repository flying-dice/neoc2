//! Modules of libraries that were built apart from this program, as [`neoc_module::interface`] says.

use std::ffi::{CString, c_int, c_void};

pub(crate) mod data;
#[cfg(test)]
mod tests;

use luau_sys::*;
use neoc_module::{
    KeptData,
    interface::{
        DEEPEST_MODULE, Function, List, MAX_PARAMETERS, MOST_FUNCTIONS_AND_MODULES,
        MOST_NAME_BYTES, Module, NamedData, Payload, Returned, Text, kind,
    },
};

use crate::{
    integer::add_types,
    state::{self, State, c_function, set_function_with_data},
    typed::{Argument, Value},
};

/// The kinds with one type in Rust, for arguments and results: what it is, and how a payload has it. The others have their own places:
///
/// - `DATA` is in `data.rs`.
/// - What only a result can be is in `is_result` and `give` of this macro: `NOTHING`, `LIST_OF_TEXT` and `LIST_OF_BYTES`.
/// - `ERROR` and `PANIC` are in `give_or_raise`.
macro_rules! kinds {
    ($($KIND:ident, $Type:ty, $to_payload:expr, $from_payload:expr;)*) => {
        fn is_argument(kind: u32) -> bool {
            matches!(kind, kind::DATA $(| kind::$KIND)*)
        }

        fn is_result(kind: u32) -> bool {
            is_argument(kind)
                || matches!(
                    kind,
                    kind::NOTHING | kind::LIST_OF_TEXT | kind::LIST_OF_BYTES
                )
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
                _ => unreachable!("`Check` refuses what is not in the list"),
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
                    kind::NOTHING => <()>::give((), state),
                    kind::LIST_OF_TEXT | kind::LIST_OF_BYTES => {
                        data::give_texts(state, payload.texts.items())
                    }
                    _ => unreachable!("`Check` refuses what is not in the list"),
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

/// The functions of a library that is loaded into this process.
pub struct NativeModule(&'static Module);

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
            let module = module.as_ref().ok_or("it could not make its module")?;
            Check::new().module(module, 1)?;
            Ok(Self(module))
        }
    }

    /// Leaves a table with the functions on top of `l`.
    ///
    /// # Safety
    /// `l` must be running a protected call.
    pub(crate) unsafe fn push(self, l: *mut lua_State) {
        // SAFETY: as above, and `new` has checked the module.
        unsafe { push(l, self.0) }
    }
}

/// Finds out whether this program can offer a module. What is there several times counts each time, because each place gets a table and
/// names of its own.
struct Check {
    functions_and_modules: usize,
    name_bytes: usize,
}

impl Check {
    /// Counts the module of the library, and each module then what is in it.
    fn new() -> Self {
        Self {
            functions_and_modules: 1,
            name_bytes: 0,
        }
    }

    /// `depth` counts this module and those around it.
    ///
    /// # Safety
    /// The module must be as [`NativeModule::new`] asks for it.
    unsafe fn module(&mut self, module: &Module, depth: usize) -> Result<(), String> {
        if depth > DEEPEST_MODULE {
            return Err(format!(
                "it has more than {DEEPEST_MODULE} modules in each other"
            ));
        }
        // SAFETY: as above.
        unsafe {
            let (functions, modules) = (module.functions.items(), module.modules.items());
            self.functions_and_modules += functions.len() + modules.len();
            if self.functions_and_modules > MOST_FUNCTIONS_AND_MODULES {
                return Err(format!(
                    "it has more than {MOST_FUNCTIONS_AND_MODULES} functions and modules"
                ));
            }
            for function in functions {
                let name = self.name(&function.name)?;
                let parameters = function.parameters.items();
                if parameters.len() > MAX_PARAMETERS {
                    return Err(format!(
                        "'{name}' takes more than {MAX_PARAMETERS} arguments"
                    ));
                }
                let is_known = parameters.iter().all(|kind| is_argument(*kind))
                    && is_result(function.result)
                    && function.flags == 0;
                if !is_known {
                    return Err(format!("'{name}' needs a newer version of neoc"));
                }
            }
            for inner in modules {
                self.name(&inner.name)?;
                self.module(inner, depth + 1)?;
            }
        }
        Ok(())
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

/// # Safety
/// `l` must be running a protected call, and `module` must have passed [`Check`].
unsafe fn push(l: *mut lua_State, module: &'static Module) {
    // SAFETY: as above. Luau copies the names. Each level leaves its table on the stack.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules inside modules".as_ptr());
        let functions = module.functions.items();
        if functions
            .iter()
            .any(|function| needs_integer_types(function.result))
        {
            add_types(l);
        }
        lua_createtable(l, 0, functions.len().try_into().unwrap_or(0));
        for function in functions {
            let data = (&raw const *function).cast();
            set_function_with_data(l, -2, &c_text(&function.name), data, c_function(call));
        }
        for inner in module.modules.items() {
            push(l, inner);
            lua_setfield(l, -2, c_text(&inner.name).as_ptr());
        }
        lua_setreadonly(l, -1, 1);
    }
}

/// # Safety
/// The name must have passed [`Check`].
unsafe fn c_text(name: &Text) -> CString {
    // SAFETY: as above, so there is no zero in it.
    unsafe { CString::from_vec_unchecked(name.items().to_vec()) }
}

/// What every native function is in Luau.
fn call(state: State<'_>) -> state::Returned<'_> {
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

    // SAFETY: `push` gave the function this data, which has passed `Check` and is there forever.
    let function = unsafe { &*state.data().cast::<Function>() };
    let mut arguments = [Payload { unsigned: 0 }; MAX_PARAMETERS];
    // SAFETY: as above.
    let parameters = unsafe { function.parameters.items() };
    let mut kept = KeptData::default();
    for ((payload, kind), index) in arguments.iter_mut().zip(parameters).zip(1..) {
        *payload = read(&state, index, *kind, &mut kept);
    }
    let mut result = FreedLater(Returned {
        kind: kind::NOTHING,
        payload: Payload { unsigned: 0 },
        free: None,
        owner: std::ptr::null_mut::<c_void>(),
    });
    // SAFETY: the arguments are of the kinds that the function asks for. Until this call ends, Luau keeps the
    // arguments themselves, and `kept` has all of plain data.
    unsafe { (function.call)(arguments.as_ptr(), &mut result.0) };
    // SAFETY: the module says which kind the payload is, and it is there until `result` is dropped.
    unsafe { give_or_raise(state, function, &result.0) }
}

/// # Safety
/// `returned` must be what this function has returned, and must stay there during the call.
unsafe fn give_or_raise<'call>(
    state: State<'call>,
    function: &Function,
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
            kind if kind == function.result => give(state, kind, payload),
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
/// The text must come from a module, be of a kind that is UTF-8, and be there for `'a`.
unsafe fn utf8<'a>(text: &Text) -> &'a str {
    // SAFETY: as above.
    unsafe { str::from_utf8_unchecked(text.items()) }
}
