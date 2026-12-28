//! Modules of libraries that were built apart from this program, as [`neoc_module::interface`] says.

use std::{
    ffi::{CString, c_int, c_void},
    io,
    pin::Pin,
    sync::{Arc, LazyLock, Mutex, PoisonError},
    task::{Context, Poll},
};

mod copies;
pub(crate) mod data;
#[cfg(test)]
mod tests;

use copies::{Copies, NoRoom};
use luau_sys::*;
use neoc_module::{
    KeptData,
    interface::{
        DEEPEST_MODULE, Function, List, MAX_PARAMETERS, MOST_FUNCTIONS_AND_MODULES,
        MOST_NAME_BYTES, Module, NamedData, Payload, Returned, Text, flag, kind,
    },
};
use tokio::{
    runtime::{Builder, Handle, Runtime},
    sync::Semaphore,
    task::{JoinError, JoinHandle},
};

use crate::{
    integer::add_types,
    limits::{HeldByCall, collect, hold_for_call, no_room_for_call, room_for_call},
    schedule::{Call, Finish},
    state::{self, State, async_c_function, c_function, set_function_with_data},
    tasks::with_tasks,
    typed::{Argument, Value, catch_panic, raise_panic_message},
    vm::Vm,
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
        fn read(
            state: &State<'_>,
            argument: c_int,
            kind: u32,
            copies: &mut Copies,
        ) -> Result<Payload, NoRoom> {
            Ok(match kind {
                kind::DATA => data::read(state, argument, copies)?,
                $(kind::$KIND => {
                    // What this points to is Luau's, and not in `held`.
                    let mut held = <$Type as Argument>::hold(state, argument);
                    $to_payload(<$Type as Argument>::lend(&mut held))
                },)*
                _ => unreachable!("`Check` refuses what is not in the list"),
            })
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

const KNOWN_FLAGS: u32 = flag::ON_THREAD;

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
                    && function.flags & !KNOWN_FLAGS == 0;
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
            let native = if function.flags & flag::ON_THREAD == 0 {
                c_function(call)
            } else {
                async_c_function(call_on_thread)
            };
            set_function_with_data(l, -2, &c_text(&function.name), data, native);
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

/// What native functions are in Luau, but for those of [`call_on_thread`].
fn call(state: State<'_>) -> state::Returned<'_> {
    let function = called_function(&state);
    let answer = Arguments::read(&state, function).pass_to(function);
    // SAFETY: the function has returned this, and it is there until `answer` is dropped.
    unsafe { give_or_raise(state, function, &answer.returned) }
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
fn call_on_thread(state: &State<'_>) -> Call {
    // Luau raises this too, but only once the call has been given away. It would run then, and the next call that waits could get its result.
    // SAFETY: the call is running.
    if unsafe { lua_isyieldable(state.as_raw()) } == 0 {
        state.raise("attempt to yield across metamethod/C-call boundary");
    }
    let function = called_function(state);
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
                give_or_raise(state, function, &answer.returned)
            },
            // It neither panics nor is canceled while the script waits, so there was no thread for it.
            _ => raise_panic_message(&state, "the system gave no thread for this call"),
        });
        finish
    })
}

/// The arguments of a call. The thread that runs the function takes them, or its end takes them back. A canceled task
/// of tokio would keep them until a thread is free.
type NotStarted = Arc<Mutex<Option<OwnArguments>>>;

/// If the script ends before the function has started, it is not called any more. One that runs already goes on.
struct CanceledWithCall {
    not_started: NotStarted,
    task: JoinHandle<Option<Answer<OwnArguments>>>,
}

impl CanceledWithCall {
    fn start(
        threads: &Handle,
        function: &'static Function,
        arguments: OwnArguments,
        // Dropped when the function has returned.
        thread: impl Send + 'static,
    ) -> Self {
        let not_started = NotStarted::new(Mutex::new(Some(arguments)));
        let to_start = not_started.clone();
        let task = threads.spawn_blocking(move || {
            // Until the function returns, also if the script has ended before that. A canceled call has it until tokio is done with this
            // task, or a script could make more and more of them.
            let _thread = thread;
            Some(take(&to_start)?.pass_to(function))
        });
        Self { not_started, task }
    }
}

fn take(not_started: &NotStarted) -> Option<OwnArguments> {
    // Nothing panics while it is locked.
    let mut not_started = not_started.lock().unwrap_or_else(PoisonError::into_inner);
    not_started.take()
}

impl Future for CanceledWithCall {
    type Output = Result<Option<Answer<OwnArguments>>, JoinError>;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.task).poll(context)
    }
}

impl Drop for CanceledWithCall {
    fn drop(&mut self) {
        drop(take(&self.not_started));
    }
}

fn called_function(state: &State<'_>) -> &'static Function {
    // SAFETY: `push` gave the function this data, which has passed `Check` and is there forever.
    unsafe { &*state.data().cast() }
}

struct Arguments {
    payloads: [Payload; MAX_PARAMETERS],
    /// Has what the payloads point to, unless that is Luau's.
    _kept: KeptData,
}

impl Arguments {
    /// Raises an error in the script if it passed something else than the function takes.
    fn read(state: &State<'_>, function: &Function) -> Self {
        let mut copies = Copies::new(usize::MAX);
        let payloads = read_payloads(state, function, &mut copies, |_, text| Ok(text));
        let Ok(payloads) = payloads else {
            unreachable!("nobody has as much as there is room for");
        };
        Self {
            payloads,
            _kept: copies.finish().0,
        }
    }

    /// Calls the function, which must be the one that these were read for.
    fn pass_to(self, function: &Function) -> Answer<Self> {
        Answer {
            returned: self.returned_by(function),
            _arguments: self,
        }
    }

    /// The result can point into these.
    fn returned_by(&self, function: &Function) -> Returned {
        let mut returned = Returned {
            kind: kind::NOTHING,
            payload: Payload { unsigned: 0 },
            free: None,
            owner: std::ptr::null_mut::<c_void>(),
        };
        // SAFETY: the arguments are of the kinds that the function asks for.
        unsafe { (function.call)(self.payloads.as_ptr(), &mut returned) };
        returned
    }
}

/// Raises an error in the script if it passed something else than the function takes. `keep` gets each text, which is Luau's.
fn read_payloads(
    state: &State<'_>,
    function: &Function,
    copies: &mut Copies,
    keep: impl Fn(&mut Copies, Text) -> Result<Text, NoRoom>,
) -> Result<[Payload; MAX_PARAMETERS], NoRoom> {
    let mut payloads = [Payload { unsigned: 0 }; MAX_PARAMETERS];
    for ((payload, kind), index) in payloads.iter_mut().zip(kinds_of(function)).zip(1..) {
        *payload = read(state, index, *kind, copies)?;
        if matches!(*kind, kind::TEXT | kind::BYTES) {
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
    fn read(state: &State<'_>, function: &Function) -> Self {
        let l = state.as_raw();
        // SAFETY: the call is running.
        unsafe {
            Self::read_if_room(state, function)
                .or_else(|NoRoom| {
                    collect(l);
                    Self::read_if_room(state, function)
                })
                .unwrap_or_else(|NoRoom| state.raise(no_room_for_call(l)))
        }
    }

    fn read_if_room(state: &State<'_>, function: &Function) -> Result<Self, NoRoom> {
        let l = state.as_raw();
        // SAFETY: the call is running.
        let mut copies = Copies::new(unsafe { room_for_call(l) });
        copies.add(size_of::<Self>())?;
        let payloads = read_payloads(state, function, &mut copies, |copies, text| {
            // SAFETY: Luau still has it.
            copies.text(unsafe { text.items() })
        })?;
        let (kept, bytes) = copies.finish();
        // Reading can take memory of Luau, for its stack.
        // SAFETY: the call is running.
        if bytes > unsafe { room_for_call(l) } {
            return Err(NoRoom);
        }
        Ok(Self {
            arguments: Arguments {
                payloads,
                _kept: kept,
            },
            // SAFETY: the call is running.
            _held: unsafe { hold_for_call(l, bytes) },
        })
    }

    /// As [`Arguments::pass_to`].
    fn pass_to(self, function: &Function) -> Answer<Self> {
        Answer {
            returned: self.arguments.returned_by(function),
            _arguments: self,
        }
    }
}

fn kinds_of(function: &Function) -> &'static [u32] {
    // SAFETY: the function comes from a library that is never unloaded.
    unsafe { function.parameters.items() }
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
            kind::PANIC => state.raise(format_args!(
                "{}: {}",
                state.function_name(),
                utf8(&payload.text)
            )),
            kind if kind == function.result => give(state, kind, payload),
            _ => {
                let name = state.function_name();
                state.raise(format_args!("'{name}' did not return what its module says"))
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
