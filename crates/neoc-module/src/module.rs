use std::{
    mem,
    panic::{self, AssertUnwindSafe},
    sync::OnceLock,
    time::Duration,
};

use crate::{
    NeocFunction,
    interface::{
        self, Call, CallThatCanAsk, DEEPEST_MODULE, List, Payload, Returned, Text, flag, kind, v2,
    },
    object::{DescribedType, TypeOf},
    typed::{self, Function, FunctionThatCanAsk, drop_panic},
};

/// The functions that scripts get, by their names, and modules inside this one.
#[derive(Default)]
pub struct Module {
    functions: Vec<Described>,
    modules: Vec<(&'static str, Self)>,
    /// How many modules are in each other inside of this one.
    height: usize,
}

/// A function or method, from which both interfaces are made, so that they cannot differ.
pub(crate) struct Described {
    pub(crate) name: &'static str,
    pub(crate) parameters: &'static [u32],
    /// The type of each parameter that is an object.
    pub(crate) types: &'static [Option<TypeOf>],
    pub(crate) result: u32,
    pub(crate) result_type: Option<TypeOf>,
    /// The kinds of the values of a listed result.
    pub(crate) listed: &'static [u32],
    /// The type of each of these that is an object.
    pub(crate) listed_types: &'static [Option<TypeOf>],
    pub(crate) flags: u32,
    pub(crate) call: Call,
}

/// What a library exports.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct Libraries {
    pub v1: &'static interface::Module,
    pub v2: &'static v2::Library,
}

impl Module {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an ordinary Rust function.
    ///
    /// It takes up to 8 arguments: `f64`, `bool`, `&str`, `&[u8]`, whole numbers of up to 64 bits, [`Data`](crate::Data) for
    /// any table, and a `Vec` of `&str` or `&[u8]` for a list of texts. A script can leave out an `Option` of one of these but
    /// `Data`. An [`Exact`](crate::Exact) argument does not convert between numbers and texts. It returns nothing, one of these but the lists, `String`, `Vec<u8>`, a `Vec` of `String` or `Vec<u8>`, or an
    /// `Option` of one of these. It can also return several results: a tuple of 2 to 8 of these, or an `Option` of such a
    /// tuple, which is one `nil` if it is `None`. Or it returns a `Result` of one of all these with an error that implements
    /// [`ErrorCode`](crate::ErrorCode). A `&str` or `&[u8]` that it returns must be borrowed from an argument. A
    /// script that passes something else gets an error, as it does for an `Err`, and for a panic. For a name with several
    /// signatures there is [`Either`](crate::Either).
    ///
    /// For a value of a type that the script chooses, as in a map, it takes and returns an [`Item`](crate::Item), or takes a [`Key`](crate::Key)
    /// to compare it. It can return an `Option<Item>` too, but cannot take one.
    ///
    /// For a value of any kind, which it only takes, such as Rust's `drop` does, it takes an [`Anything`](crate::Anything). Then it
    /// runs on the thread of the script only, and has the limits on its other arguments, as for an `Object<T>` that it takes.
    ///
    /// It can also take and return [objects](crate::Object), of types that implement [`ScriptObject`](crate::ScriptObject): it reads one as a
    /// `&T`, changes it as a `&mut T`, and takes it as an `Object<T>`. Then it runs on the thread of the script only. A text that it returns can
    /// be borrowed from an object that it reads or changes. It returns an `Option<Object<T>>` for one that need not be there, but cannot take
    /// one. One that takes an object as `Object<T>` cannot have an `Option`, a `Vec` or an [`Exact`](crate::Exact) argument, but for an
    /// `Option` of a 64-bit integer. An `Object<T>` or `Option<Object<T>>` can also be one of several results, as in
    /// `(Object<Reader>, Object<Writer>)`. For loops over an object there is [`Methods::iterable`](crate::Methods::iterable).
    ///
    /// It can run on several threads at once. A closure must name the types of its arguments, and cannot capture anything:
    ///
    /// ```compile_fail
    /// let captured = 1.0;
    /// neoc_module::Module::new().function("get", move || captured);
    /// ```
    ///
    /// A text is only there during the call:
    ///
    /// ```compile_fail
    /// fn keep(text: &'static str) {}
    /// neoc_module::Module::new().function("keep", keep);
    /// ```
    pub fn function<F, Arguments, R>(self, name: &'static str, function: F) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        self.function_with_flags(name, function, 0)
    }

    /// As [`Self::function`], for one that can take long, such as a search on several threads or a request to a server.
    ///
    /// `neoc` calls it on another thread. The coroutine that called it waits for the result, and the others of the script go on. The
    /// function is an ordinary one that returns when it is done. It gets copies of its arguments, and can use as many threads
    /// as it likes. For async code, it can start a runtime of its own and block on that.
    ///
    /// A script waits for it before it ends, also if it closes the coroutine. If something stops the script, such as a limit of its host, the
    /// function goes on, and nobody gets the result. [`Self::function_that_can_ask`] is for one that stops then. If it has not started by
    /// then, because all threads are busy, it never does. The end of
    /// `neoc`, such as with `exit`, ends it wherever it is. So write a file under another name first, and rename it when it is complete.
    ///
    /// It cannot have [objects](crate::Object), which stay on the thread of the script. One that needs long for something opens what it needs itself,
    /// and returns plain data.
    ///
    /// ```compile_fail
    /// # use neoc_module::{Module, ScriptObject};
    /// struct Database;
    /// impl ScriptObject for Database {
    ///     const NAME: &'static str = "Database";
    /// }
    /// fn count(database: &Database) -> u32 {
    ///     0
    /// }
    ///
    /// Module::new().function_on_thread("count", count);
    /// ```
    ///
    /// Nor can it give one among several results:
    ///
    /// ```compile_fail
    /// # use neoc_module::{Module, Object, ScriptObject};
    /// struct Database;
    /// impl ScriptObject for Database {
    ///     const NAME: &'static str = "Database";
    /// }
    ///
    /// Module::new().function_on_thread("open", || (Object::new(Database), 1.0));
    /// ```
    ///
    /// ```compile_fail
    /// # use neoc_module::{Module, Object, ScriptObject, Waiting};
    /// struct Database;
    /// impl ScriptObject for Database {
    ///     const NAME: &'static str = "Database";
    /// }
    ///
    /// Module::new().function_that_can_ask("open", |_: &Waiting| (1.0, Some(Object::new(Database))));
    /// ```
    ///
    /// A metamethod such as `__index` and the function given to `table.sort` or `string.gsub` cannot wait, so a call from there is an error, and the
    /// function does not run. If a module calls it while it loads, `require` fails, but the function and the rest of the module still run.
    ///
    /// ```
    /// # use neoc_module::Module;
    /// fn lines(file: &str) -> Option<f64> {
    ///     let text = std::fs::read_to_string(file).ok()?;
    ///     Some(text.lines().count() as f64)
    /// }
    ///
    /// let module = Module::new().function_on_thread("lines", lines);
    /// ```
    pub fn function_on_thread<F, Arguments, R>(self, name: &'static str, function: F) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        const {
            assert!(
                !has_object(
                    <F as Function<'static, Arguments, R>>::TYPES,
                    <F as Function<'static, Arguments, R>>::RESULT_TYPE,
                    <F as Function<'static, Arguments, R>>::RESULT_LISTED_TYPES,
                ),
                "a function on another thread cannot have objects: they stay on the thread of the script"
            );
            assert!(
                !has_anything(<F as Function<'static, Arguments, R>>::PARAMETERS),
                "a function on another thread cannot have an `Anything`, which can be an object"
            );
        }
        self.function_with_flags(name, function, flag::ON_THREAD)
    }

    /// As [`Self::function_on_thread`], for one that stops when nobody waits for its result any more, such as after a limit of the host.
    /// It takes a [`&Waiting`](crate::Waiting) first, and then what any such function takes. It asks that between its steps.
    ///
    /// No script runs when `neoc` drops a call, so a package cannot tell the library itself. A coroutine that a script closes is another
    /// matter: the call is still waited for, and [`is_over`](crate::Waiting::is_over) stays false. A package sees that in Luau.
    ///
    /// A `neoc` that does not know this refuses the library.
    ///
    /// ```
    /// use neoc_module::{Module, Waiting};
    ///
    /// fn count(waiting: &Waiting, to: u32) -> u32 {
    ///     let mut count = 0;
    ///     while count < to && !waiting.is_over() {
    ///         count += 1;
    ///     }
    ///     count
    /// }
    ///
    /// Module::new().function_that_can_ask("count", count);
    /// ```
    pub fn function_that_can_ask<F, Arguments, R>(mut self, name: &'static str, function: F) -> Self
    where
        F: for<'call> FunctionThatCanAsk<'call, Arguments, R> + Sync + 'static,
    {
        const {
            assert!(
                !has_object(
                    <F as FunctionThatCanAsk<'static, Arguments, R>>::TYPES,
                    <F as FunctionThatCanAsk<'static, Arguments, R>>::RESULT_TYPE,
                    <F as FunctionThatCanAsk<'static, Arguments, R>>::RESULT_LISTED_TYPES,
                ),
                "a function on another thread cannot have objects: they stay on the thread of the script"
            );
            assert!(
                !has_anything(<F as FunctionThatCanAsk<'static, Arguments, R>>::PARAMETERS),
                "a function on another thread cannot have an `Anything`, which can be an object"
            );
        }
        self.functions.push(Described::that_can_ask(name, function));
        self
    }

    /// Adds a function of `neoc`, which scripts get here under its [name](NeocFunction::name). The library has no code for it and calls
    /// nothing: it only says which one it wants, and `neoc` puts its own there. A `neoc` that does not know it refuses the library, and so does
    /// another host that does not offer it.
    ///
    /// ```
    /// # use neoc_module::{Module, NeocFunction};
    /// let tasks = Module::new().from_neoc(NeocFunction::Spawn).from_neoc(NeocFunction::Wait);
    /// ```
    pub fn from_neoc(mut self, function: NeocFunction) -> Self {
        self.functions.push(Described {
            name: function.name(),
            parameters: &[],
            types: &[],
            result: kind::NOTHING,
            result_type: None,
            listed: &[],
            listed_types: &[],
            flags: flag::FROM_NEOC,
            call: of_neoc,
        });
        self
    }

    fn function_with_flags<F, Arguments, R>(
        mut self,
        name: &'static str,
        function: F,
        flags: u32,
    ) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        self.functions.push(Described::new(name, function, flags));
        self
    }

    /// Adds a module, which scripts get as a table in this one.
    ///
    /// # Panics
    /// If more modules are in each other than `neoc` takes. Without this, a far deeper one would end the process where it is
    /// converted or dropped.
    pub fn module(mut self, name: &'static str, module: Self) -> Self {
        self.height = self.height.max(module.height + 1);
        assert!(
            self.height < DEEPEST_MODULE,
            "more than {DEEPEST_MODULE} modules in each other"
        );
        self.modules.push((name, module));
        self
    }

    /// Adds what is in another module, and inside its modules. That takes the place of what has the same name here.
    #[doc(hidden)]
    pub fn with_additions(mut self, added: Self) -> Self {
        for function in added.functions {
            self.functions.retain(|one| one.name != function.name);
            self.modules.retain(|(name, _)| *name != function.name);
            self.functions.push(function);
        }
        for (name, module) in added.modules {
            self.functions.retain(|one| one.name != name);
            let before = self.modules.iter().position(|(one, _)| *one == name);
            let before = before.map(|place| self.modules.remove(place).1);
            self = self.module(name, before.unwrap_or_default().with_additions(module));
        }
        self
    }

    /// The types of objects that the functions of all modules use, and then those that the methods of these use.
    ///
    /// # Panics
    /// If a method does not take its object first.
    fn used_types(&self) -> Vec<DescribedType> {
        let mut types = Vec::new();
        let mut modules = vec![self];
        while let Some(module) = modules.pop() {
            add_types(&mut types, &module.functions);
            modules.extend(module.modules.iter().map(|(_, module)| module));
        }
        let mut described = 0;
        while described < types.len() {
            // Out of the list while it grows.
            let methods = mem::take(&mut types[described].methods);
            let object = &types[described];
            for method in &methods {
                let first = method.types.first().copied().flatten();
                assert!(
                    first.is_some_and(|first| first.is(object.of)),
                    "the method '{}' of '{}' does not take `{}` first",
                    method.name,
                    object.name,
                    (object.of.name)()
                );
            }
            add_types(&mut types, &methods);
            types[described].methods = methods;
            described += 1;
        }
        types
    }

    /// What it returns is never freed, so this is only for a library that is complete.
    fn v1(&self, name: &'static str) -> interface::Module {
        interface::Module {
            name: text(name),
            functions: leak_list(self.functions.iter().map(Described::v1)),
            modules: leak_list(self.modules.iter().map(|(name, module)| module.v1(name))),
        }
    }

    /// As [`Self::v1`], with what [`Self::used_types`] has returned for the library.
    fn v2(&self, name: &'static str, types: &[DescribedType]) -> v2::Module {
        v2::Module {
            name: text(name),
            functions: leak_list(self.functions.iter().map(|function| function.v2(types))),
            modules: leak_list(
                self.modules
                    .iter()
                    .map(|(name, module)| module.v2(name, types)),
            ),
        }
    }

    /// Only the first interface, for a program that builds a module in. It stays there until the process ends.
    #[doc(hidden)]
    pub fn into_library(self) -> &'static interface::Module {
        self.used_types();
        Box::leak(Box::new(self.v1("")))
    }

    /// Both interfaces, for [`export`](crate::export). They stay there until the process ends.
    #[doc(hidden)]
    pub fn into_libraries(self) -> Libraries {
        let types = self.used_types();
        let described = types.iter().map(|object| v2::ObjectType {
            name: text(object.name),
            methods: leak_list(object.methods.iter().map(|method| method.v2(&types))),
            flags: 0,
            free: object.free,
        });
        let v2 = v2::Library {
            module: self.v2("", &types),
            types: leak_list(described),
        };
        Libraries {
            v1: Box::leak(Box::new(self.v1(""))),
            v2: Box::leak(Box::new(v2)),
        }
    }
}

impl Described {
    pub(crate) fn new<F, Arguments, R>(name: &'static str, function: F, flags: u32) -> Self
    where
        F: for<'call> Function<'call, Arguments, R> + Sync + 'static,
    {
        typed::forget_function(function);
        // The function takes any lifetime, so it cannot keep an argument that is only there for a call.
        Self {
            name,
            parameters: <F as Function<'static, Arguments, R>>::PARAMETERS,
            types: <F as Function<'static, Arguments, R>>::TYPES,
            result: <F as Function<'static, Arguments, R>>::RESULT,
            result_type: <F as Function<'static, Arguments, R>>::RESULT_TYPE,
            listed: <F as Function<'static, Arguments, R>>::RESULT_LISTED,
            listed_types: <F as Function<'static, Arguments, R>>::RESULT_LISTED_TYPES,
            flags,
            call: <F as Function<'static, Arguments, R>>::call,
        }
    }

    fn that_can_ask<F, Arguments, R>(name: &'static str, function: F) -> Self
    where
        F: for<'call> FunctionThatCanAsk<'call, Arguments, R> + Sync + 'static,
    {
        typed::forget_function(function);
        let call: CallThatCanAsk = <F as FunctionThatCanAsk<'static, Arguments, R>>::call_asking;
        // As in `new`.
        Self {
            name,
            parameters: <F as FunctionThatCanAsk<'static, Arguments, R>>::PARAMETERS,
            types: <F as FunctionThatCanAsk<'static, Arguments, R>>::TYPES,
            result: <F as FunctionThatCanAsk<'static, Arguments, R>>::RESULT,
            result_type: <F as FunctionThatCanAsk<'static, Arguments, R>>::RESULT_TYPE,
            listed: <F as FunctionThatCanAsk<'static, Arguments, R>>::RESULT_LISTED,
            listed_types: <F as FunctionThatCanAsk<'static, Arguments, R>>::RESULT_LISTED_TYPES,
            flags: flag::ON_THREAD | flag::CAN_ASK,
            // SAFETY: both are function pointers. `flag::CAN_ASK` says which one this is, so whoever calls it casts it back.
            call: unsafe { mem::transmute::<CallThatCanAsk, Call>(call) },
        }
    }

    fn v1(&self) -> interface::Function {
        interface::Function {
            name: text(self.name),
            parameters: if self.listed.is_empty() {
                List::new(self.parameters)
            } else {
                followed_by(self.parameters.iter().copied(), self.listed.iter().copied())
            },
            result: self.result,
            flags: self.flags,
            call: self.call,
        }
    }

    /// The types of the objects that it takes and returns.
    fn types_used(&self) -> impl Iterator<Item = TypeOf> {
        let values = self.types.iter().chain([&self.result_type]);
        let values = values.chain(self.listed_types);
        values.filter_map(|used| *used)
    }

    /// The types must have all that this function uses.
    fn v2(&self, types: &[DescribedType]) -> v2::Function {
        let value = |kind, used: Option<TypeOf>| {
            let place = used.map(|used| types.iter().position(|object| object.of.is(used)));
            let place = place.map(|place| place.expect("`used_types` has found it"));
            v2::Value {
                kind,
                object: place.map_or(0, |place| place as u32),
            }
        };
        let parameters = self.parameters.iter().zip(self.types);
        let listed = self.listed.iter().zip(self.listed_types);
        let listed = listed.map(|(kind, used)| value(*kind, *used));
        v2::Function {
            name: text(self.name),
            parameters: followed_by(parameters.map(|(kind, used)| value(*kind, *used)), listed),
            result: value(self.result, self.result_type),
            flags: self.flags,
            call: self.call,
        }
    }
}

/// What [`Module::from_neoc`] has in place of code. `neoc` never calls it.
unsafe extern "C" fn of_neoc(_: *const Payload, result: *mut Returned) {
    let message = "this function is one of neoc, which the library cannot run";
    // SAFETY: the caller has room for the result there.
    unsafe {
        result.write(Returned {
            kind: kind::PANIC,
            payload: Payload {
                text: text(message),
            },
            free: None,
            owner: std::ptr::null_mut(),
        });
    }
}

/// Adds the types of objects that the functions use, each once.
fn add_types(types: &mut Vec<DescribedType>, functions: &[Described]) {
    for used in functions.iter().flat_map(Described::types_used) {
        if !types.iter().any(|known| known.of.is(used)) {
            types.push((used.describe)());
        }
    }
}

/// Whether one of them is an `Anything`, which names no type, but can be an object.
pub(crate) const fn has_anything(parameters: &[u32]) -> bool {
    let mut place = 0;
    while place < parameters.len() {
        if parameters[place] == kind::ANYTHING {
            return true;
        }
        place += 1;
    }
    false
}

pub(crate) const fn has_object(
    parameters: &[Option<TypeOf>],
    result: Option<TypeOf>,
    listed: &[Option<TypeOf>],
) -> bool {
    result.is_some() || has_type(parameters) || has_type(listed)
}

const fn has_type(types: &[Option<TypeOf>]) -> bool {
    let mut place = 0;
    while place < types.len() {
        if types[place].is_some() {
            return true;
        }
        place += 1;
    }
    false
}

fn leak_list<T>(items: impl Iterator<Item = T>) -> List<T> {
    List::new(items.collect::<Vec<_>>().leak())
}

/// The list of the parameters, with what a listed result has behind them in the same array.
fn followed_by<T>(parameters: impl Iterator<Item = T>, listed: impl Iterator<Item = T>) -> List<T> {
    let mut all: Vec<T> = parameters.collect();
    let count = all.len();
    all.extend(listed);
    // Of the whole array, so that the pointer may read all of it.
    List {
        first: all.leak().as_ptr(),
        count,
    }
}

fn text(text: &'static str) -> Text {
    List::new(text.as_bytes())
}

/// For [`export`](crate::export): makes the library once, when it is first asked for. `None` if that panics. Rust has printed it, and `neoc`
/// refuses a library without a module.
#[doc(hidden)]
pub fn make_once(made: &OnceLock<Libraries>, module: impl FnOnce() -> Module) -> Option<Libraries> {
    // Unwind safe: after a panic, nothing of what `module` made is used.
    let library = panic::catch_unwind(AssertUnwindSafe(|| {
        *made.get_or_init(|| module().into_libraries())
    }));
    library.map_err(drop_panic).ok()
}

/// For [`export`](crate::export): calls the flush hook of the author. A panic in it counts as false.
#[doc(hidden)]
pub fn flush_with(flush: fn(Duration) -> bool, milliseconds: u32) -> u32 {
    let limit = Duration::from_millis(milliseconds.into());
    // Unwind safe: nothing here is used after a panic.
    let is_done = panic::catch_unwind(AssertUnwindSafe(|| flush(limit)));
    is_done.map_err(drop_panic).unwrap_or(false).into()
}

/// For [`export`](crate::export): calls the release hook of the author. A panic does not leave it.
#[doc(hidden)]
pub fn release_with(release: fn()) {
    // Unwind safe: nothing here is used after a panic.
    let released = panic::catch_unwind(AssertUnwindSafe(release));
    let _ = released.map_err(drop_panic);
}

/// Makes this library a native module: `export!(function)`, with a function that returns the [`Module`]. Once in a library.
///
/// A library that has output of its own on the way, such as in a queue for a thread that writes it, can add a flush hook:
/// `export!(function, flush: hook)`, where `hook` is a `fn(Duration) -> bool`. It writes out what was queued before the call,
/// returns within the given time, and says whether all of it is written. `neoc` calls it before the program ends and before it
/// asks at the terminal, on any thread and also several at once, as [`interface::FlushEntry`](crate::interface::FlushEntry) says.
///
/// ```
/// use std::time::Duration;
///
/// use neoc_module::Module;
///
/// fn flush(_limit: Duration) -> bool {
///     true
/// }
///
/// neoc_module::export!(Module::new, flush: flush);
/// # assert_eq!(neoc_module_flush_v1(1), 1);
/// ```
///
/// A library that keeps something open for the VM that asked for it, such as a file in a `thread_local!`, can add a release hook:
/// `export!(function, release: hook)`, or `export!(function, flush: hook, release: other)`, where the release hook is a `fn()`. It
/// lets go of what the VM of the calling thread has. `neoc` calls it when the program ends by `exit`, as
/// [`interface::ReleaseEntry`](crate::interface::ReleaseEntry) says.
///
/// ```
/// use std::{cell::RefCell, fs::File};
///
/// use neoc_module::Module;
///
/// thread_local! {
///     static OPEN: RefCell<Vec<File>> = RefCell::default();
/// }
///
/// fn release() {
///     // It is gone already if the thread is ending.
///     let _ = OPEN.try_with(|open| open.borrow_mut().clear());
/// }
///
/// neoc_module::export!(Module::new, release: release);
/// # neoc_module_release_v1();
/// ```
#[macro_export]
macro_rules! export {
    // Only the arms below use this one.
    (@release $release:expr) => {
        // The name is `interface::RELEASE_ENTRY`.
        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_release_v1() {
            $crate::release_with($release)
        }
    };
    ($module:expr, release: $release:expr) => {
        $crate::export!($module);
        $crate::export!(@release $release);
    };
    ($module:expr, flush: $flush:expr, release: $release:expr) => {
        $crate::export!($module, flush: $flush);
        $crate::export!(@release $release);
    };
    ($module:expr, flush: $flush:expr) => {
        $crate::export!($module);

        // The name is `interface::FLUSH_ENTRY`.
        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_flush_v1(milliseconds: u32) -> u32 {
            $crate::flush_with($flush, milliseconds)
        }
    };
    ($module:expr) => {
        fn neoc_module_libraries() -> ::std::option::Option<$crate::Libraries> {
            static MODULE: ::std::sync::OnceLock<$crate::Libraries> = ::std::sync::OnceLock::new();
            // A panic must not leave the functions below, so `make_once` catches it.
            $crate::make_once(&MODULE, || ($module)())
        }

        // The names are `interface::ENTRY` and `interface::v2::ENTRY`.
        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_v1() -> *const $crate::interface::Module {
            neoc_module_libraries().map_or(::std::ptr::null(), |libraries| libraries.v1)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_v2() -> *const $crate::interface::v2::Library {
            neoc_module_libraries().map_or(::std::ptr::null(), |libraries| libraries.v2)
        }

        // The name is `interface::HELD_ENTRY`. It does not install the allocator that counts, which only the library itself
        // can do: its crate can be linked into a program too.
        #[unsafe(no_mangle)]
        pub extern "C" fn neoc_module_held_v1() -> *const ::std::sync::atomic::AtomicIsize {
            $crate::held()
        }
    };
}

#[cfg(test)]
mod tests {
    use std::{
        ptr,
        sync::atomic::{AtomicU32, Ordering},
    };

    use super::*;
    use crate::{Methods, Object, ScriptObject, Waiting};

    /// An author can have names like those that the macro uses.
    #[allow(dead_code, unused_imports)]
    mod with_names_of_its_own {
        use Status::*;

        enum Status {
            Ok(u32),
            Err(u32),
            Some,
            None,
        }

        crate::export!(crate::Module::new);
    }

    fn nested(depth: usize) -> Module {
        (1..depth).fold(Module::new(), |module, _| {
            Module::new().module("inner", module)
        })
    }

    #[test]
    fn modules_can_be_in_each_other_as_deep_as_neoc_takes_them() {
        assert_eq!(nested(DEEPEST_MODULE).height, DEEPEST_MODULE - 1);
    }

    struct Shelf;
    struct Rack;

    impl ScriptObject for Shelf {
        const NAME: &'static str = "Shelf";

        fn methods(methods: Methods<Self>) -> Methods<Self> {
            methods.add("swap", swap)
        }
    }

    impl ScriptObject for Rack {
        const NAME: &'static str = "Rack";
    }

    fn open() -> Object<Shelf> {
        Object::new(Shelf)
    }

    fn count(_: &Shelf) -> u32 {
        0
    }

    fn swap(_: &mut Shelf, _: Object<Rack>) {}

    fn kind_and_type(value: v2::Value) -> (u32, u32) {
        (value.kind, value.object)
    }

    #[test]
    fn both_interfaces_say_the_same() {
        let inner = Module::new().function("count", count);
        let library = Module::new()
            .function("open", open)
            .module("inner", inner)
            .into_libraries();
        // SAFETY: just made, and never freed.
        unsafe {
            let types = library.v2.types.items();
            let names: Vec<_> = types.iter().map(|object| object.name.items()).collect();
            assert_eq!(names, [&b"Shelf"[..], b"Rack"]);
            assert_eq!(types[0].flags, 0);

            let [open] = library.v2.module.functions.items() else {
                panic!("one function");
            };
            assert_eq!(kind_and_type(open.result), (kind::OBJECT, 0));
            let [count] = library.v2.module.modules.items()[0].functions.items() else {
                panic!("one function");
            };
            let [shelf] = count.parameters.items() else {
                panic!("one parameter");
            };
            assert_eq!(kind_and_type(*shelf), (kind::OBJECT, 0));
            assert_eq!(kind_and_type(count.result), (kind::U32, 0));
            let [swap] = types[0].methods.items() else {
                panic!("one method");
            };
            let [shelf, rack] = swap.parameters.items() else {
                panic!("two parameters");
            };
            assert_eq!(kind_and_type(*shelf), (kind::OBJECT_TO_CHANGE, 0));
            assert_eq!(kind_and_type(*rack), (kind::OBJECT_TO_TAKE, 1));

            let [open] = library.v1.functions.items() else {
                panic!("one function");
            };
            assert_eq!(open.result, kind::OBJECT);
            let count = &library.v1.modules.items()[0].functions.items()[0];
            assert_eq!(count.parameters.items(), [kind::OBJECT]);
        }
    }

    /// The names of the types, and for each method the places of the types of its parameters and result.
    fn types_of(library: Libraries) -> Vec<(&'static str, Vec<Vec<u32>>)> {
        // SAFETY: just made, and never freed.
        unsafe {
            let types = library.v2.types.items().iter();
            types
                .map(|object| {
                    let methods = object.methods.items().iter().map(|method| {
                        let values = method.parameters.items().iter().chain([&method.result]);
                        values.map(|value| value.object).collect()
                    });
                    let name = str::from_utf8(object.name.items()).expect("it was a `str`");
                    (name, methods.collect())
                })
                .collect()
        }
    }

    #[test]
    fn types_that_use_each_other_are_each_described_once() {
        struct Chicken;
        struct Egg;
        fn lay(_: &Chicken) -> Object<Egg> {
            Object::new(Egg)
        }
        fn hatch(_: Object<Egg>) -> Object<Chicken> {
            Object::new(Chicken)
        }
        impl ScriptObject for Chicken {
            const NAME: &'static str = "Chicken";

            fn methods(methods: Methods<Self>) -> Methods<Self> {
                methods.add("lay", lay)
            }
        }
        impl ScriptObject for Egg {
            const NAME: &'static str = "Egg";

            fn methods(methods: Methods<Self>) -> Methods<Self> {
                methods.add("hatch", hatch)
            }
        }
        let library = Module::new()
            .function("open", || Object::new(Chicken))
            .into_libraries();
        assert_eq!(
            types_of(library),
            [("Chicken", vec![vec![0, 1]]), ("Egg", vec![vec![1, 0]])]
        );
    }

    #[test]
    fn a_type_that_only_a_method_uses_is_described() {
        let library = Module::new().function("count", count).into_libraries();
        assert_eq!(
            types_of(library),
            [("Shelf", vec![vec![0, 1, 0]]), ("Rack", Vec::new())]
        );
    }

    #[test]
    #[should_panic(
        expected = "the method 'count' of 'Crate' does not take `neoc_module::module::tests::a_method_takes_its_object_first::Crate` first"
    )]
    fn a_method_takes_its_object_first() {
        struct Crate;
        impl ScriptObject for Crate {
            const NAME: &'static str = "Crate";

            fn methods(methods: Methods<Self>) -> Methods<Self> {
                methods.add("count", count)
            }
        }
        Module::new()
            .function("open", || Object::new(Crate))
            .into_libraries();
    }

    #[test]
    fn a_function_returns_and_frees_its_object_through_the_pointer() {
        static DROPPED: AtomicU32 = AtomicU32::new(0);
        struct Counted;
        impl Drop for Counted {
            fn drop(&mut self) {
                DROPPED.fetch_add(1, Ordering::Relaxed);
                panic!("a bug");
            }
        }
        impl ScriptObject for Counted {
            const NAME: &'static str = "Counted";
        }
        fn open() -> Object<Counted> {
            Object::new(Counted)
        }
        let library = Module::new().function("open", open).into_libraries();
        let mut result = Returned {
            kind: kind::NOTHING,
            payload: Payload { unsigned: 0 },
            free: None,
            owner: ptr::null_mut(),
        };
        // SAFETY: the function has no parameters, and `free` gets what it has returned, once. A panic in it does not leave it.
        unsafe {
            let open = &library.v2.module.functions.items()[0];
            (open.call)(ptr::null(), &mut result);
            assert_eq!(result.kind, kind::OBJECT);
            // The object is apart from what `free` of the result is for.
            assert!(result.free.is_none());
            (library.v2.types.items()[0].free)(result.payload.object);
        }
        assert_eq!(DROPPED.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn both_interfaces_say_which_function_of_neoc_they_want() {
        let inner = NeocFunction::ALL
            .iter()
            .fold(Module::new(), |module, function| {
                module.from_neoc(*function)
            });
        let library = Module::new().module("neoc", inner).into_libraries();
        // SAFETY: just made, and never freed. The stub has no arguments to read.
        unsafe {
            let v1 = library.v1.modules.items()[0].functions.items();
            let v2 = library.v2.module.modules.items()[0].functions.items();
            let count = NeocFunction::ALL.len();
            assert_eq!((v1.len(), v2.len()), (count, count));
            for ((v1, v2), function) in v1.iter().zip(v2).zip(NeocFunction::ALL) {
                let name = function.name().as_bytes();
                assert_eq!((v1.name.items(), v2.name.items()), (name, name));
                assert_eq!(NeocFunction::from_name(function.name()), Some(*function));
                assert_eq!((v1.flags, v2.flags), (flag::FROM_NEOC, flag::FROM_NEOC));
                assert_eq!(v1.parameters.count + v2.parameters.count, 0);
                assert_eq!(v1.result, kind::NOTHING);
                assert_eq!(kind_and_type(v2.result), (kind::NOTHING, 0));
                for call in [v1.call, v2.call] {
                    let mut result = Returned {
                        kind: kind::NOTHING,
                        payload: Payload { unsigned: 0 },
                        free: None,
                        owner: ptr::null_mut(),
                    };
                    call(ptr::null(), &mut result);
                    assert_eq!(result.kind, kind::PANIC);
                }
            }
            assert_eq!(library.v2.types.count, 0);
        }
        assert_eq!(NeocFunction::from_name("cancel"), None);
    }

    struct Basket(Vec<String>);

    impl<'a> IntoIterator for &'a Basket {
        type Item = &'a String;
        type IntoIter = std::slice::Iter<'a, String>;

        fn into_iter(self) -> Self::IntoIter {
            self.0.iter()
        }
    }

    impl ScriptObject for Basket {
        const NAME: &'static str = "Basket";

        fn methods(methods: Methods<Self>) -> Methods<Self> {
            methods.iterable(String::clone)
        }
    }

    struct Crates(Basket);

    impl<'a> IntoIterator for &'a Crates {
        type Item = &'a String;
        type IntoIter = std::slice::Iter<'a, String>;

        fn into_iter(self) -> Self::IntoIter {
            self.0.0.iter()
        }
    }

    impl ScriptObject for Crates {
        const NAME: &'static str = "Crates";

        fn methods(methods: Methods<Self>) -> Methods<Self> {
            methods.iterable(|_: &String| Object::new(Basket(Vec::new())))
        }
    }

    /// The flags, and the kind and type of the parameter and of the result of a method that takes one value.
    fn of_method(method: &v2::Function) -> (u32, (u32, u32), (u32, u32)) {
        // SAFETY: the list is leaked.
        let [parameter] = (unsafe { method.parameters.items() }) else {
            panic!("one parameter");
        };
        (
            method.flags,
            kind_and_type(*parameter),
            kind_and_type(method.result),
        )
    }

    #[test]
    fn an_iterable_type_has_the_two_methods_of_a_loop_and_a_type_of_iterators() {
        fn open() -> Object<Crates> {
            Object::new(Crates(Basket(Vec::new())))
        }
        let library = Module::new().function("open", open).into_libraries();
        // SAFETY: just made, and never freed.
        unsafe {
            let types = library.v2.types.items();
            let names: Vec<_> = types.iter().map(|object| object.name.items()).collect();
            // The entries are objects, whose type has a loop of its own.
            assert_eq!(
                names,
                [
                    &b"Crates"[..],
                    b"Crates iterator",
                    b"Basket",
                    b"Basket iterator"
                ]
            );
            let methods: Vec<_> = types
                .iter()
                .map(|object| {
                    assert_eq!(object.flags, 0);
                    let [method] = object.methods.items() else {
                        panic!("one method");
                    };
                    of_method(method)
                })
                .collect();
            assert_eq!(
                methods,
                [
                    (flag::STARTS_LOOP, (kind::OBJECT, 0), (kind::OBJECT, 1)),
                    (flag::NEXT, (kind::OBJECT_TO_CHANGE, 1), (kind::OBJECT, 2)),
                    (flag::STARTS_LOOP, (kind::OBJECT, 2), (kind::OBJECT, 3)),
                    (flag::NEXT, (kind::OBJECT_TO_CHANGE, 3), (kind::TEXT, 0)),
                ]
            );
        }
    }

    #[test]
    fn the_first_interface_says_what_makes_neoc_refuse_it() {
        fn find() -> Option<Object<Basket>> {
            None
        }
        let library = Module::new().function("find", find).into_libraries();
        // SAFETY: just made, and never freed.
        unsafe {
            let [v1] = library.v1.functions.items() else {
                panic!("one function");
            };
            // v1 has no types, so a `neoc` that only knows it refuses these kinds.
            assert_eq!((v1.result, v1.flags), (kind::OPTIONAL_OBJECT, 0));
            let [v2] = library.v2.module.functions.items() else {
                panic!("one function");
            };
            assert_eq!(kind_and_type(v2.result), (kind::OPTIONAL_OBJECT, 0));
        }
    }

    #[test]
    fn a_function_that_can_ask_reads_what_it_gets_first_in_both_interfaces() {
        let library = Module::new()
            .function_that_can_ask("ask", |waiting: &Waiting, number: u32| {
                number + u32::from(waiting.is_over())
            })
            .into_libraries();
        // SAFETY: just made, and never freed. The flag says what `call` is, and it gets one `u32` and room for a result.
        unsafe {
            let v1 = &library.v1.functions.items()[0];
            let v2 = &library.v2.module.functions.items()[0];
            assert_eq!((v1.flags, v2.flags), (17, 17));
            for (call, is_over) in [(v1.call, 0), (v2.call, 1)] {
                let call = mem::transmute::<Call, CallThatCanAsk>(call);
                let waiting = interface::Waiting {
                    is_over: AtomicU32::new(is_over),
                };
                let mut result = Returned {
                    kind: kind::NOTHING,
                    payload: Payload { unsigned: 0 },
                    free: None,
                    owner: ptr::null_mut(),
                };
                call(&waiting, &Payload { unsigned: 41 }, &mut result);
                let expected = 41 + u64::from(is_over);
                assert_eq!(
                    (result.kind, result.payload.unsigned),
                    (kind::U32, expected)
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "more than 100 modules in each other")]
    fn deeper_modules_are_not_even_made() {
        nested(1_000_000);
    }
}
