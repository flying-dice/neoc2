//! What lets [`Module::function`](crate::Module::function) take an ordinary Rust function.

use std::{
    any::Any,
    ffi::c_void,
    fmt::Display,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::{self, NonNull},
    sync::atomic::Ordering,
};

use crate::{
    data::{Data, KeptData, text_as_data, too_deep},
    interface::{self, List, MAX_PARAMETERS, NamedData, Payload, Returned, Text, kind},
    module::{has_anything, has_object},
    object::TypeOf,
};

/// An error with a code, so that scripts need not match its text to know what failed.
///
/// A script gets a table with `code` and `message`, and `tostring` puts the place in the script before the message.
pub trait ErrorCode: Display {
    fn code(&self) -> &str;
}

impl<E: ErrorCode + ?Sized> ErrorCode for Box<E> {
    fn code(&self) -> &str {
        (**self).code()
    }
}

/// A function that takes these `Arguments`, a tuple, and returns an `R`, in a call as long as `'call`.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as it is",
    note = "it can take up to 8 arguments: `f64`, `bool`, `&str`, `&[u8]`, `neoc_module::Data`, whole numbers of up to \
            64 bits, a `Vec` of `&str` or `&[u8]`, an `Option` of one of these but `Data`, and a `neoc_module::Exact` of one of these \
            but `Data` and the 64-bit integers. An object is \
            a `&T` to read it, a `&mut T` to change it, or a `neoc_module::Object<T>` to take it, with a `T` that implements \
            `neoc_module::ScriptObject`. A value of a type that the script chooses is a `neoc_module::Item`, or a `neoc_module::Key` \
            to compare it. A value of any kind, which the function only takes, is a `neoc_module::Anything`, not on another thread or \
            in an `Either`",
    note = "it can return `()`, `f64`, `bool`, `String`, `Vec<u8>`, a `&str` or `&[u8]` from its arguments, whole numbers of \
            up to 64 bits, a `Vec` of `String` or `Vec<u8>`, `neoc_module::Data`, an `Option` of one of these but `()`, a tuple of \
            2 to 8 of all these, or an `Option` of such a tuple, a `neoc_module::Object<T>` of a `neoc_module::ScriptObject` or an \
            `Option` of one, or a `neoc_module::Item` or an `Option` of one, both also in a tuple, or a `Result` of one of these and \
            an error with a `neoc_module::ErrorCode`",
    note = "a closure must name the types of its arguments, and cannot return a borrowed text: only a `fn` can"
)]
pub trait Function<'call, Arguments, R>: Sized {
    #[doc(hidden)]
    const PARAMETERS: &'static [u32];
    #[doc(hidden)]
    const RESULT: u32;
    /// The kinds of the values of a result of the kind [`LISTED`](kind::LISTED), which go behind those of the parameters.
    #[doc(hidden)]
    const RESULT_LISTED: &'static [u32];
    /// The type of each value in [`Self::RESULT_LISTED`] that is an object.
    #[doc(hidden)]
    const RESULT_LISTED_TYPES: &'static [Option<TypeOf>];
    /// The type of each parameter that is an object.
    #[doc(hidden)]
    const TYPES: &'static [Option<TypeOf>];
    #[doc(hidden)]
    const RESULT_TYPE: Option<TypeOf>;

    /// Whether what the script passed is of the kinds that the function takes. `kinds` are those of the places that `neoc`
    /// fills.
    ///
    /// # Safety
    /// `kinds` must be as many as the parameters, `arguments` must have a payload of each of them, and a kind must be the
    /// one of the parameter at its place, or `DATA`.
    #[doc(hidden)]
    unsafe fn fit(kinds: &[u32], arguments: *const Payload) -> bool;

    /// Reads the arguments, and calls the function. A panic goes on to the caller.
    ///
    /// # Safety
    /// As for [`Self::fit`], and [`forget_function`] must have been called with the function.
    #[doc(hidden)]
    unsafe fn run(kinds: &[u32], arguments: *const Payload) -> Returned;

    /// What `neoc` calls: a [`Call`](crate::interface::Call).
    ///
    /// # Safety
    /// As that says, and [`forget_function`] must have been called with the function.
    #[doc(hidden)]
    unsafe extern "C" fn call(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: as above. `neoc` passes arguments of these kinds, which stay until it has freed the result, and has room for
        // the result.
        unsafe { result.write(catch_panic(|| Self::run(Self::PARAMETERS, arguments))) };
    }
}

/// Tells a function whether anybody still waits for its result. See [`Module::function_that_can_ask`](crate::Module::function_that_can_ask).
///
/// The function borrows it for one call, so it cannot keep it. It can share it with threads that end before it returns:
///
/// ```
/// use neoc_module::{Module, Waiting};
///
/// fn search(waiting: &Waiting) -> bool {
///     std::thread::scope(|threads| {
///         threads.spawn(|| waiting.is_over()).join().unwrap_or(true)
///     })
/// }
///
/// Module::new().function_that_can_ask("search", search);
/// ```
///
/// A thread that can go on after the call cannot have it:
///
/// ```compile_fail
/// use neoc_module::{Module, Waiting};
///
/// fn search(waiting: &Waiting) {
///     std::thread::spawn(move || waiting.is_over());
/// }
///
/// Module::new().function_that_can_ask("search", search);
/// ```
#[repr(transparent)]
pub struct Waiting(pub(crate) interface::Waiting);

impl Waiting {
    /// Whether nobody waits any more. Then stop: what the function returns is lost. Once true, it stays true.
    ///
    /// It is true when a limit has stopped the request or the script, when the host has stopped the script, and when the script or
    /// module has failed for good. It stays false for a coroutine that the script only closes, because `neoc` then still waits for the
    /// call. It wakes nothing, so ask between steps that end on their own.
    pub fn is_over(&self) -> bool {
        self.0.is_over.load(Ordering::Acquire) != 0
    }
}

/// A function as [`Function`], with a [`&Waiting`](Waiting) before its `Arguments`.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as a function that can ask",
    note = "it takes a `&neoc_module::Waiting`, and then what a function for `Module::function_on_thread` takes, and returns \
            what such a one returns. An `Either` of these is not possible"
)]
pub trait FunctionThatCanAsk<'call, Arguments, R>: Sized {
    #[doc(hidden)]
    const PARAMETERS: &'static [u32];
    #[doc(hidden)]
    const RESULT: u32;
    #[doc(hidden)]
    const RESULT_LISTED: &'static [u32];
    #[doc(hidden)]
    const RESULT_LISTED_TYPES: &'static [Option<TypeOf>];
    #[doc(hidden)]
    const TYPES: &'static [Option<TypeOf>];
    #[doc(hidden)]
    const RESULT_TYPE: Option<TypeOf>;

    /// Reads the arguments, and calls the function. A panic goes on to the caller.
    ///
    /// # Safety
    /// As for [`Function::run`], with arguments of the kinds in [`Self::PARAMETERS`].
    #[doc(hidden)]
    unsafe fn run(waiting: &Waiting, arguments: *const Payload) -> Returned;

    /// What `neoc` calls: a [`CallThatCanAsk`](crate::interface::CallThatCanAsk).
    ///
    /// # Safety
    /// As that says, and [`forget_function`] must have been called with the function.
    #[doc(hidden)]
    unsafe extern "C" fn call_asking(
        waiting: *const interface::Waiting,
        arguments: *const Payload,
        result: *mut Returned,
    ) {
        // SAFETY: as for `Function::call`. `waiting` is there until this returns, and the reference is gone by then. A `Waiting` is an
        // `interface::Waiting` in all but its type.
        unsafe {
            let waiting = &*waiting.cast::<Waiting>();
            result.write(catch_panic(|| Self::run(waiting, arguments)));
        }
    }
}

impl<'call, F, R> FunctionThatCanAsk<'call, (), R> for F
where
    F: Fn(&Waiting) -> R + 'static,
    R: Outcome<During<'call> = R>,
{
    const PARAMETERS: &'static [u32] = &[];
    const RESULT: u32 = R::KIND;
    const RESULT_LISTED: &'static [u32] = R::LISTED;
    const RESULT_LISTED_TYPES: &'static [Option<TypeOf>] = R::LISTED_TYPES;
    const TYPES: &'static [Option<TypeOf>] = &[];
    const RESULT_TYPE: Option<TypeOf> = R::TYPE;

    #[inline]
    unsafe fn run(waiting: &Waiting, _: *const Payload) -> Returned {
        // SAFETY: as above.
        unsafe { R::give(forgotten_function::<F>()(waiting)) }
    }
}

/// Keeps others from implementing the traits below. `neoc` follows the pointers in what these return.
pub trait Sealed {}

/// A type that a function can take.
pub trait Argument: Sealed {
    /// The same type, borrowed for one call.
    type During<'call>;

    #[doc(hidden)]
    const KIND: u32;
    /// Of the object that it is, if it is one.
    #[doc(hidden)]
    const TYPE: Option<TypeOf> = None;
    /// Whether [`Self::read`] can fail.
    #[doc(hidden)]
    const CAN_BE_REFUSED: bool = false;

    /// Whether this is the kind of value that the type is for. It does not look at the range.
    #[doc(hidden)]
    fn fits_data(data: &interface::Data) -> bool;

    /// Reads it from plain data. The error says what was expected.
    ///
    /// # Safety
    /// The data must come from `neoc` as the interface says, and what it points to must be there for `'call`.
    #[doc(hidden)]
    unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String>;

    /// Reads it from a payload of [`Self::KIND`]. A kind of its own has been checked by `neoc`.
    ///
    /// # Safety
    /// The payload must be of this kind, and what it points to must be there for `'call`.
    #[doc(hidden)]
    #[inline]
    unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
        // SAFETY: as above, so this is the payload of a `DATA`.
        unsafe { Self::read_data(&*payload.data) }
    }
}

/// What can be read from plain data, so that a script can leave it out, as an `Option`, and so that it can be [`Exact`].
pub trait CanBeLeftOut: Argument {}

/// An argument for which a number is no text and a text no number. Alone, an `f64` or `&str` also takes the other one,
/// converted as Luau's own functions do it. Here that is an error, such as for a generic function of which a module has only
/// the text signature, although Rust also calls it with numbers. It can be of each type that an `Option` can have.
///
/// ```
/// use neoc_module::{Exact, Module};
///
/// fn larger<'a>(one: Exact<&'a str>, other: Exact<&'a str>) -> String {
///     one.0.max(other.0).to_owned()
/// }
///
/// Module::new().function("larger", larger);
/// ```
///
/// A 64-bit integer is not in plain data:
///
/// ```compile_fail
/// use neoc_module::{Exact, Module};
///
/// Module::new().function("get", |number: Exact<u64>| number.0);
/// ```
pub struct Exact<T>(pub T);

/// A [`Value`] that can be one of several results: not `()` or several itself.
pub trait Single: Value {}

/// A type that a function can return, or that can be in the `Ok` of its `Result`.
pub trait Value: Sealed {
    /// The same type, borrowed from the arguments of one call.
    type During<'call>;

    #[doc(hidden)]
    const KIND: u32;
    /// Of the object that it is, if it is one.
    #[doc(hidden)]
    const TYPE: Option<TypeOf> = None;
    /// The kinds of its values, if [`Self::KIND`] is [`LISTED`](kind::LISTED).
    #[doc(hidden)]
    const LISTED: &'static [u32] = &[];
    /// The type of each of [`Self::LISTED`] that is an object.
    #[doc(hidden)]
    const LISTED_TYPES: &'static [Option<TypeOf>] = &[];
    /// Frees the object that the payload of [`Self::give`] has, if it is one.
    #[doc(hidden)]
    const FREE_OBJECT: Option<unsafe extern "C" fn(*mut c_void)> = None;

    #[doc(hidden)]
    fn give(value: Self::During<'_>) -> Returned;
}

/// What a function returns: a [`Value`], or a `Result` with one.
pub trait Outcome: Sealed {
    type During<'call>;

    #[doc(hidden)]
    const KIND: u32;
    /// Of the object that it is, if it is one.
    #[doc(hidden)]
    const TYPE: Option<TypeOf> = None;
    #[doc(hidden)]
    const LISTED: &'static [u32];
    #[doc(hidden)]
    const LISTED_TYPES: &'static [Option<TypeOf>];

    #[doc(hidden)]
    fn give(outcome: Self::During<'_>) -> Returned;
}

/// Keeps a function that captures nothing, so that [`forgotten_function`] finds it. For `neoc` too.
#[doc(hidden)]
pub const fn forget_function<F>(function: F) {
    const {
        assert!(
            size_of::<F>() == 0,
            "a function for scripts cannot capture anything"
        );
        assert!(
            !mem::needs_drop::<F>(),
            "what a function captures would never be dropped"
        );
    };
    mem::forget(function);
}

/// # Safety
/// [`forget_function`] must have been called with an `F`, so it has no size.
#[doc(hidden)]
#[inline]
pub unsafe fn forgotten_function<F>() -> &'static F {
    // SAFETY: a value without a size is at every aligned address.
    unsafe { NonNull::<F>::dangling().as_ref() }
}

// Without arguments there is nothing to borrow from. The compiler cannot tell the two `Fn` of the other functions apart
// here.
impl<'call, F, R> Function<'call, (), R> for F
where
    F: Fn() -> R + 'static,
    R: Outcome<During<'call> = R>,
{
    const PARAMETERS: &'static [u32] = &[];
    const RESULT: u32 = R::KIND;
    const RESULT_LISTED: &'static [u32] = R::LISTED;
    const RESULT_LISTED_TYPES: &'static [Option<TypeOf>] = R::LISTED_TYPES;
    const TYPES: &'static [Option<TypeOf>] = &[];
    const RESULT_TYPE: Option<TypeOf> = R::TYPE;

    unsafe fn fit(_: &[u32], _: *const Payload) -> bool {
        true
    }

    #[inline]
    unsafe fn run(_: &[u32], _: *const Payload) -> Returned {
        // SAFETY: as above.
        unsafe { R::give(forgotten_function::<F>()()) }
    }
}

/// One argument of a function, or the return of the error for it. Only in an `unsafe` block, as for [`read_place`].
macro_rules! argument {
    ($Argument:ident, $kind:expr, $arguments:ident, $index:literal) => {
        match read_place::<$Argument>($kind, &*$arguments.add($index)) {
            Ok(argument) => argument,
            Err(expected) => return refused($index, &expected),
        }
    };
}

macro_rules! function {
    ($($Argument:ident $index:literal)*) => {
        impl<'call, F, R, $($Argument),*> Function<'call, ($($Argument,)*), R> for F
        where
            // The first tells the types from the function, the second is what is called.
            F: Fn($($Argument),*) -> R + Fn($($Argument::During<'call>),*) -> R::During<'call> + 'static,
            $($Argument: Argument,)*
            R: Outcome,
        {
            const PARAMETERS: &'static [u32] = &[$($Argument::KIND),*];
            const RESULT: u32 = R::KIND;
            const RESULT_LISTED: &'static [u32] = R::LISTED;
            const RESULT_LISTED_TYPES: &'static [Option<TypeOf>] = R::LISTED_TYPES;
            const TYPES: &'static [Option<TypeOf>] = {
                // Here, as this is evaluated for every function that scripts get.
                assert!(
                    !($(is_taken($Argument::KIND))||*) || !($($Argument::CAN_BE_REFUSED)||*),
                    "a function that takes an `Object` or an `Anything` cannot have an `Option`, but of a 64-bit integer, a `Vec` of \
                     texts or an `Exact`: `neoc` has given the object away when the library checks these, so a wrong value would destroy it"
                );
                &[$($Argument::TYPE),*]
            };
            const RESULT_TYPE: Option<TypeOf> = R::TYPE;

            unsafe fn fit(kinds: &[u32], arguments: *const Payload) -> bool {
                // SAFETY: as above.
                unsafe { $(fits_place::<$Argument>(kinds[$index], &*arguments.add($index)))&&* }
            }

            #[inline]
            #[allow(non_snake_case)]
            unsafe fn run(kinds: &[u32], arguments: *const Payload) -> Returned {
                // SAFETY: as above.
                unsafe {
                    // First what it takes for itself, which is the library's by now: so it is dropped if there is no memory for another argument.
                    $(let $Argument = if is_taken($Argument::KIND) {
                        Some(argument!($Argument, kinds[$index], arguments, $index))
                    } else {
                        None
                    };)*
                    // A refusal drops no object that the function was to take: `TYPES` rules out that there is both.
                    $(let $Argument = match $Argument {
                        Some(taken) => taken,
                        None => argument!($Argument, kinds[$index], arguments, $index),
                    };)*
                    R::give(forgotten_function::<F>()($($Argument),*))
                }
            }
        }

        impl<'call, F, R, $($Argument),*> FunctionThatCanAsk<'call, ($($Argument,)*), R> for F
        where
            // As above.
            F: Fn(&Waiting, $($Argument),*) -> R
                + Fn(&Waiting, $($Argument::During<'call>),*) -> R::During<'call>
                + 'static,
            $($Argument: Argument,)*
            R: Outcome,
        {
            const PARAMETERS: &'static [u32] = &[$($Argument::KIND),*];
            const RESULT: u32 = R::KIND;
            const RESULT_LISTED: &'static [u32] = R::LISTED;
            const RESULT_LISTED_TYPES: &'static [Option<TypeOf>] = R::LISTED_TYPES;
            // `function_that_can_ask` refuses objects.
            const TYPES: &'static [Option<TypeOf>] = &[$($Argument::TYPE),*];
            const RESULT_TYPE: Option<TypeOf> = R::TYPE;

            #[inline]
            #[allow(non_snake_case)]
            unsafe fn run(waiting: &Waiting, arguments: *const Payload) -> Returned {
                // SAFETY: as above.
                unsafe {
                    $(let $Argument = argument!($Argument, $Argument::KIND, arguments, $index);)*
                    R::give(forgotten_function::<F>()(waiting, $($Argument),*))
                }
            }
        }
    };
}

/// Whether an argument of this kind takes an object for the function.
const fn is_taken(kind: u32) -> bool {
    matches!(kind, kind::OBJECT_TO_TAKE | kind::ANYTHING)
}

/// # Safety
/// The payload must be of `kind`, which is the one of the type or `DATA`.
unsafe fn fits_place<T: Argument>(kind: u32, payload: &Payload) -> bool {
    // A kind of its own has been checked by `neoc`.
    // SAFETY: otherwise it is a `DATA`.
    (kind == T::KIND && kind != kind::DATA) || T::fits_data(unsafe { &*payload.data })
}

/// # Safety
/// As for [`fits_place`], and what the payload points to must be there for `'call`.
#[inline]
unsafe fn read_place<'call, T: Argument>(
    kind: u32,
    payload: &Payload,
) -> Result<T::During<'call>, String> {
    // SAFETY: as above. A kind that is not the one of the type is `DATA`.
    unsafe {
        if kind == T::KIND {
            T::read(payload)
        } else {
            T::read_data(&*payload.data)
        }
    }
}

/// The error for a wrong argument, at this place from 0 on. `neoc` puts the name of the function in front.
#[cold]
fn refused(place: usize, expected: &str) -> Returned {
    let message = format!("invalid argument #{} ({expected})", place + 1);
    give_text(kind::PANIC, message)
}

/// Two functions with one name, as `luau_vm::Either`, for a Rust function whose caller chooses a type. A script gets the one
/// whose arguments are of the kinds that it passed: numbers, texts, `true` and `false`, or tables. It gets the second one
/// only if that is so for it and not for the first. So if neither is, the first one gets them, as if it were alone. Only the
/// kinds count: a number that does not fit into the type of the one it gets is an error, also if the other one could take
/// it. For more than two, one of them is an `Either` too.
///
/// ```
/// use neoc_module::{Either, Module};
///
/// let double = Either(|number: f64| number * 2.0, |text: &str| text.repeat(2));
/// Module::new().function("double", double);
/// ```
///
/// If the two differ in an argument, or have one that goes through plain data anyway, such as an `Option<f64>`, then every argument
/// does. So the library sees what the script passed, and the text `"1"` is no number at any place. Plain data has no 64-bit
/// integers, so such a pair with one, or with an `Option` of one, does not compile:
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|number: u64| number, |text: &str| text.len() as u32));
/// ```
///
/// Nor if both have the integer, and only another argument differs:
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|number: u64, _: f64| number, |number: u64, _: &str| number));
/// ```
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|_: Option<u64>| 1.0, |_: &str| 2.0));
/// ```
///
/// Plain data is no way for an [`Item`](crate::Item) or a [`Key`](crate::Key) either, which also take any number or text. So neither can
/// be in such a pair, unless there is nothing to choose:
///
/// ```compile_fail
/// use neoc_module::{Data, Either, Item, Module};
///
/// Module::new().function("get", Either(|_: Item| 1.0, |_: Data| 2.0));
/// ```
///
/// ```compile_fail
/// use neoc_module::{Either, Key, Module};
///
/// Module::new().function("get", Either(|_: Key, _: f64| 1.0, |_: Key, _: &str| 2.0));
/// ```
///
/// Nor can only one of two have it as its result:
///
/// ```compile_fail
/// use neoc_module::{Either, Item, Module};
///
/// Module::new().function("get", Either(|_: f64| None::<Item>, |_: &str| 2.0));
/// ```
///
/// Plain data cannot hold several results either. So two functions of which one returns such a result, or a 64-bit integer,
/// must return the same types:
///
/// ```
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|number: f64| (number, number, number, number), |_: &str| (1.0, 2.0, 3.0, 4.0)));
/// ```
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|number: f64| (number, number, number, number), |_: &str| (1.0, 2.0, 3.0, true)));
/// ```
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|number: f64| (number, number), |text: &str| text.len() as u32));
/// ```
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|_: f64| Some((1.0, 2.0)), |_: &str| (1.0, 2.0)));
/// ```
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|_: f64| Some(1_i64), |_: &str| 1_i64));
/// ```
///
/// Both take the same number of arguments. A script's `nil` looks the same as an argument that it left out, so with two
/// numbers the choice could differ from that of `luau_vm::Either`:
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|number: f64| number, |text: &str, _: Option<f64>| text.len() as u32));
/// ```
///
/// If one returns `()`, so must the other. Plain data would turn it into a `nil`, where a script gets no result:
///
/// ```compile_fail
/// use neoc_module::{Either, Module};
///
/// Module::new().function("get", Either(|_: f64| (), |text: &str| text.len() as u32));
/// ```
///
/// Nor does one with [objects](crate::Object) compile:
///
/// ```compile_fail
/// use neoc_module::{Either, Module, Object, ScriptObject};
///
/// struct Basket;
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
/// }
///
/// Module::new().function("weigh", Either(|_: Object<Basket>| 1.0, |weight: f64| weight));
/// ```
///
/// Also not with one among several results:
///
/// ```compile_fail
/// use neoc_module::{Either, Module, Object, ScriptObject};
///
/// struct Basket;
/// impl ScriptObject for Basket {
///     const NAME: &'static str = "Basket";
/// }
///
/// Module::new().function("fill", Either(|_: f64| (Object::new(Basket), 1.0), |_: &str| (Object::new(Basket), 1.0)));
/// ```
pub struct Either<A, B>(pub A, pub B);

/// There is never an `Either` of arguments or of results. The two types only keep this apart from the functions that
/// take arguments themselves, and let the compiler infer those of `A` and `B`.
impl<'call, A, B, ArgumentsOfA, ArgumentsOfB, ResultOfA, ResultOfB>
    Function<'call, Either<ArgumentsOfA, ArgumentsOfB>, Either<ResultOfA, ResultOfB>>
    for Either<A, B>
where
    A: Function<'call, ArgumentsOfA, ResultOfA>,
    B: Function<'call, ArgumentsOfB, ResultOfB>,
{
    const PARAMETERS: &'static [u32] = const { &kinds_of_both(A::PARAMETERS, B::PARAMETERS) }
        .split_at(A::PARAMETERS.len())
        .0;
    const RESULT: u32 = {
        assert!(
            (A::RESULT == kind::NOTHING) == (B::RESULT == kind::NOTHING),
            "only one function of an `Either` returns `()`, and plain data would turn that into a `nil`"
        );
        // The kind of 4 or more values only says how many they are.
        assert!(
            A::RESULT != B::RESULT || are_same_kinds(A::RESULT_LISTED, B::RESULT_LISTED),
            "the results of the functions of an `Either` differ where one is several values, which plain data cannot hold"
        );
        result_of_both(A::RESULT, B::RESULT)
    };
    const RESULT_LISTED: &'static [u32] = A::RESULT_LISTED;
    const RESULT_LISTED_TYPES: &'static [Option<TypeOf>] = A::RESULT_LISTED_TYPES;
    const TYPES: &'static [Option<TypeOf>] = {
        assert!(
            !has_object(A::TYPES, A::RESULT_TYPE, A::RESULT_LISTED_TYPES)
                && !has_object(B::TYPES, B::RESULT_TYPE, B::RESULT_LISTED_TYPES),
            "the functions of an `Either` cannot have objects"
        );
        assert!(
            !has_anything(A::PARAMETERS) && !has_anything(B::PARAMETERS),
            "the functions of an `Either` cannot have an `Anything`"
        );
        const { &[None; MAX_PARAMETERS] }
            .split_at(Self::PARAMETERS.len())
            .0
    };
    const RESULT_TYPE: Option<TypeOf> = None;

    unsafe fn fit(kinds: &[u32], arguments: *const Payload) -> bool {
        // SAFETY: as above.
        unsafe { A::fit(kinds, arguments) || B::fit(kinds, arguments) }
    }

    #[inline]
    unsafe fn run(kinds: &[u32], arguments: *const Payload) -> Returned {
        // SAFETY: as above. `forget_function` has checked that the `Either` has no size and nothing to drop, so neither has
        // one of its functions.
        let (returned, result) = unsafe {
            if !A::fit(kinds, arguments) && B::fit(kinds, arguments) {
                (B::run(kinds, arguments), B::RESULT)
            } else {
                (A::run(kinds, arguments), A::RESULT)
            }
        };
        if result == Self::RESULT {
            returned
        } else {
            into_data(returned)
        }
    }
}

/// The kinds of the places of an [`Either`], as many as each of its functions has.
///
/// `neoc` converts a value for a kind of its own, such as the text `"1"` to a number, before the library chooses. So every
/// place is `DATA`, and the library sees what the script passed, unless there is nothing to choose: where both functions have the
/// same kinds, and none is `DATA`, which can be of different types, such as `Option<f64>` and `Option<&str>`.
const fn kinds_of_both(one: &[u32], other: &[u32]) -> [u32; MAX_PARAMETERS] {
    assert!(
        one.len() == other.len(),
        "the functions of an `Either` take different numbers of arguments, and a `nil` cannot be told from a missing one"
    );
    let mut kinds = [kind::DATA; MAX_PARAMETERS];
    let mut are_alike = true;
    let mut has_64_bits = false;
    let mut has_items = false;
    let mut place = 0;
    while place < one.len() {
        kinds[place] = one[place];
        are_alike &= one[place] == other[place] && one[place] != kind::DATA;
        has_64_bits |= is_64_bit(one[place]) || is_64_bit(other[place]);
        has_items |= is_item(one[place]) || is_item(other[place]);
        place += 1;
    }
    if are_alike {
        return kinds;
    }
    assert!(
        !has_64_bits,
        "the arguments of an `Either` go through plain data, which would lose digits of a 64-bit integer"
    );
    assert!(
        !has_items,
        "the arguments of an `Either` go through plain data, which an `Item` or `Key` cannot come from"
    );
    [kind::DATA; MAX_PARAMETERS]
}

/// The kind of result that both have, or `DATA` if they differ.
const fn result_of_both(one: u32, other: u32) -> u32 {
    if one == other {
        return one;
    }
    assert!(
        !is_64_bit(one) && !is_64_bit(other),
        "the results of the functions of an `Either` differ where one is a 64-bit integer, and plain data would lose digits of it"
    );
    assert!(
        !is_item(one) && !is_item(other),
        "the results of the functions of an `Either` differ where one is an `Item`, which cannot become plain data"
    );
    assert!(
        !kind::is_several(one) && !kind::is_several(other),
        "the results of the functions of an `Either` differ where one is several values, which plain data cannot hold"
    );
    kind::DATA
}

const fn are_same_kinds(one: &[u32], other: &[u32]) -> bool {
    if one.len() != other.len() {
        return false;
    }
    let mut place = 0;
    while place < one.len() {
        if one[place] != other[place] {
            return false;
        }
        place += 1;
    }
    true
}

const fn is_64_bit(kind: u32) -> bool {
    matches!(
        kind,
        kind::U64 | kind::I64 | kind::OPTIONAL_U64 | kind::OPTIONAL_I64
    )
}

/// A result that is only part of another one. Frees it, once, when it is dropped.
struct Inner {
    returned: Returned,
    /// Frees the object that the payload has, which is not for [`Returned::free`], until the whole result is there for `neoc`.
    free_object: Option<unsafe extern "C" fn(*mut c_void)>,
}

impl Inner {
    fn of<T: Value>(value: T::During<'_>) -> Self {
        Self {
            returned: T::give(value),
            free_object: T::FREE_OBJECT,
        }
    }

    fn without_object(returned: Returned) -> Self {
        Self {
            returned,
            free_object: None,
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(free) = self.returned.free {
            // SAFETY: it is called once, with its owner, and nothing uses the payload after this.
            unsafe { free(self.returned.owner) };
        }
        let is_object = matches!(self.returned.kind, kind::OBJECT | kind::OPTIONAL_OBJECT);
        if let Some(free) = self.free_object.filter(|_| is_object) {
            // SAFETY: the kind says which field it is.
            let object = unsafe { self.returned.payload.object };
            if !object.is_null() {
                // SAFETY: `give` of this type has made the object, which nobody else has.
                unsafe { free(object) };
            }
        }
    }
}

/// The values as one result, of this kind of [several](kind::several). If one of them has failed, that is the result, and
/// the others are freed.
fn together<const N: usize>(kind: u32, mut values: [Inner; N]) -> Returned {
    let failed = values
        .iter_mut()
        .find(|value| value.returned.kind == kind::PANIC);
    if let Some(failed) = failed {
        // What is left in its place has nothing to free.
        let nothing = plain(kind::NOTHING, Payload { unsigned: 0 });
        return mem::replace(&mut failed.returned, nothing);
    }
    let payloads = values.each_ref().map(|value| value.returned.payload);
    // The result is complete, so the objects are `neoc`'s. Its `free` must not touch them.
    for value in &mut values {
        value.free_object = None;
    }
    owned(kind, (payloads, values), |(payloads, _)| Payload {
        several: payloads.as_ptr(),
    })
}

const fn is_item(kind: u32) -> bool {
    matches!(kind, kind::ITEM | kind::OPTIONAL_ITEM | kind::KEY)
}

/// The same result as plain data, for an [`Either`] whose functions give different kinds.
fn into_data(returned: Returned) -> Returned {
    if matches!(returned.kind, kind::DATA | kind::ERROR | kind::PANIC) {
        return returned;
    }
    // An `Either` has no objects.
    let inner = Inner::without_object(returned);
    let payload = inner.returned.payload;
    let mut items = Vec::new();
    // SAFETY: the kind says which field it is. What it points to stays until `inner` is dropped.
    let (kind, payload) = unsafe {
        match inner.returned.kind {
            same @ (kind::F64 | kind::BOOL | kind::TEXT | kind::BYTES) => (same, payload),
            kind::U8 | kind::U16 | kind::U32 => {
                let number = payload.unsigned as f64;
                (kind::F64, Payload { number })
            }
            kind::I8 | kind::I16 | kind::I32 => {
                let number = payload.signed as f64;
                (kind::F64, Payload { number })
            }
            kind::USIZE => match exact(payload.unsigned.into()) {
                Ok(number) => (kind::F64, Payload { number }),
                Err(problem) => return give_text(kind::PANIC, problem),
            },
            kind::ISIZE => match exact(payload.signed.into()) {
                Ok(number) => (kind::F64, Payload { number }),
                Err(problem) => return give_text(kind::PANIC, problem),
            },
            of @ (kind::LIST_OF_TEXT | kind::LIST_OF_BYTES) => {
                let kind = if of == kind::LIST_OF_TEXT {
                    kind::TEXT
                } else {
                    kind::BYTES
                };
                let texts = payload.texts.items().iter();
                items.extend(texts.map(|&text| interface::Data {
                    kind,
                    payload: Payload { text },
                }));
                let list = List::new(&items);
                (kind::LIST, Payload { list })
            }
            _ => unreachable!("an `Either` lets no other kind become `DATA`"),
        }
    };
    let data = interface::Data { kind, payload };
    // Moving a `Vec` does not move what it has.
    owned(kind::DATA, (data, items, inner), |(data, ..)| Payload {
        data,
    })
}

/// Up to here, an `f64` holds every whole number.
const LARGEST_EXACT: i128 = 1 << 53;

/// A length or a position as a number of a script, as `luau-vm` gives it.
fn exact(value: i128) -> Result<f64, String> {
    if (-LARGEST_EXACT..=LARGEST_EXACT).contains(&value) {
        Ok(value as f64)
    } else {
        Err(format!("result is beyond 2^53: {value}"))
    }
}

/// Functions of one argument, of two, and so on: those in the brackets, and one more each time.
macro_rules! functions {
    ([$($Argument:ident $index:literal)*]) => {};
    ([$($Argument:ident $index:literal)*] $Next:ident $next:literal $($rest:tt)*) => {
        function!($($Argument $index)* $Next $next);
        functions!([$($Argument $index)* $Next $next] $($rest)*);
    };
}

functions!([] A 0 B 1 C 2 D 3 E 4 G 5 H 6 I 7);

pub(crate) fn catch_panic(run: impl FnOnce() -> Returned) -> Returned {
    // Unwind safe: `run` owns or borrows nothing that is used again after a panic.
    catch_unwind(AssertUnwindSafe(run))
        .unwrap_or_else(|panic| give_text(kind::PANIC, message_of_panic(panic)))
}

/// What a panic that was caught says. For `neoc` too, so that a bug looks the same wherever it is.
#[doc(hidden)]
pub fn message_of_panic(panic: Box<dyn Any + Send>) -> String {
    let text = panic.downcast_ref::<&str>().copied();
    let text = text.or(panic.downcast_ref::<String>().map(String::as_str));
    let message = text.unwrap_or("panicked").to_owned();
    drop_panic(panic);
    message
}

/// What a function panics with can panic again when dropped. Then that is not dropped.
#[doc(hidden)]
pub fn drop_panic(panic: Box<dyn Any + Send>) {
    if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(panic))) {
        mem::forget(again);
    }
}

/// A payload that needs no memory of its own.
pub(crate) fn plain(kind: u32, payload: Payload) -> Returned {
    Returned {
        kind,
        payload,
        free: None,
        owner: ptr::null_mut(),
    }
}

/// A payload that points to what `owner` has on the heap, once that is there to stay: before, moving the owner could make a
/// pointer into it invalid.
pub(crate) fn owned<T>(kind: u32, owner: T, payload: impl FnOnce(&T) -> Payload) -> Returned {
    unsafe extern "C" fn free<T>(owner: *mut c_void) {
        // SAFETY: `neoc` calls this once, with the pointer made below, and no longer uses the payload.
        let owner = unsafe { Box::from_raw(owner.cast::<T>()) };
        // Only texts, plain data, lists of both, items and results of these functions are in it. Dropping those does not panic.
        drop(owner);
    }

    let owner = Box::into_raw(Box::new(owner));
    Returned {
        kind,
        // SAFETY: it was made just now, and stays until `free`. A `Payload` has only pointers, no reference.
        payload: payload(unsafe { &*owner }),
        free: Some(free::<T>),
        owner: owner.cast(),
    }
}

fn give_text(kind: u32, value: impl AsRef<[u8]> + 'static) -> Returned {
    owned(kind, value, |value| Payload {
        text: List::new(value.as_ref()),
    })
}

fn give_texts(kind: u32, values: Vec<impl AsRef<[u8]> + 'static>) -> Returned {
    // Moving a `Vec` does not move what it has.
    let lists: Vec<Text> = values
        .iter()
        .map(|value| List::new(value.as_ref()))
        .collect();
    owned(kind, (lists, values), |(lists, _)| Payload {
        texts: List::new(lists),
    })
}

fn give_error(code: String, message: String) -> Returned {
    let mut kept = KeptData::default();
    let named = [("code", &code), ("message", &message)].map(|(name, text)| NamedData {
        name: List::new(name.as_bytes()),
        value: text_as_data(text),
    });
    let payload = kept.map(named.into()).payload;
    owned(kind::ERROR, (code, message, kept), |_| payload)
}

/// What a function returns that a system does not have, as `module-bindgen` writes it for a module that is for several
/// systems: an error with these words at the line of the script, without a panic, which Rust would print.
///
/// ```
/// use neoc_module::{Module, Refusal};
///
/// Module::new().function("eject", || Refusal("scripts only get it on linux"));
/// ```
pub struct Refusal(pub &'static str);

impl Sealed for Refusal {}

impl Value for Refusal {
    type During<'call> = Self;
    // It never gives a value.
    const KIND: u32 = kind::NOTHING;

    fn give(refusal: Self) -> Returned {
        give_text(kind::PANIC, refusal.0)
    }
}

impl Sealed for Data {}

/// What Luau calls the type of a value of this kind.
fn type_of(data: &interface::Data) -> &'static str {
    match data.kind {
        kind::BOOL => "boolean",
        kind::F64 => "number",
        kind::TEXT | kind::BYTES => "string",
        kind::LIST | kind::MAP => "table",
        _ => "nil",
    }
}

#[cold]
fn expected(what: &str, data: &interface::Data) -> String {
    format!("{what} expected, got {}", type_of(data))
}

impl Argument for Data {
    type During<'call> = Self;
    const KIND: u32 = kind::DATA;

    fn fits_data(_: &interface::Data) -> bool {
        true
    }

    unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String> {
        // SAFETY: as above.
        Ok(unsafe { Self::from_interface(data) })
    }
}

impl Value for Data {
    type During<'call> = Self;
    const KIND: u32 = kind::DATA;

    fn give(value: Self) -> Returned {
        let mut kept = KeptData::default();
        let Some(data) = value.to_interface(&mut kept, 0) else {
            value.drop_flat();
            return give_text(kind::PANIC, too_deep());
        };
        let data = kept.pointer_to(data);
        // Moving a text, a list or a map does not move what it has.
        owned(<Self as Value>::KIND, (value, kept), |_| Payload { data })
    }
}

impl<T: Sealed> Sealed for Option<T> {}

impl<T: Value> Value for Option<T>
where
    for<'call> T::During<'call>: IntoData,
{
    type During<'call> = Option<T::During<'call>>;
    const KIND: u32 = kind::DATA;

    fn give(value: Self::During<'_>) -> Returned {
        match value.into_data() {
            Ok(data) => <Data as Value>::give(data),
            Err(problem) => give_text(kind::PANIC, problem),
        }
    }
}

/// What can be in an `Option` that a function returns.
pub trait IntoData: Sealed {
    fn into_data(self) -> Result<Data, String>;
}

impl<T: IntoData> IntoData for Option<T> {
    fn into_data(self) -> Result<Data, String> {
        self.map_or(Ok(Data::Nothing), T::into_data)
    }
}

macro_rules! into_data {
    ($($Value:ty: |$value:ident| $data:expr;)*) => {$(
        impl IntoData for $Value {
            fn into_data(self) -> Result<Data, String> {
                let $value = self;
                Ok($data)
            }
        }
    )*};
}

into_data! {
    Data: |data| data;
    f64: |number| number.into();
    bool: |boolean| boolean.into();
    String: |text| text.into();
    &str: |text| text.into();
    u8: |number| Data::Number(number.into());
    u16: |number| Data::Number(number.into());
    u32: |number| Data::Number(number.into());
    i8: |number| Data::Number(number.into());
    i16: |number| Data::Number(number.into());
    i32: |number| Data::Number(number.into());
    Vec<u8>: |bytes| Data::Bytes(bytes);
    &[u8]: |bytes| Data::Bytes(bytes.to_vec());
    Vec<String>: |texts| Data::List(texts.into_iter().map(Data::Text).collect());
    Vec<Vec<u8>>: |texts| Data::List(texts.into_iter().map(Data::Bytes).collect());
}

impl IntoData for usize {
    fn into_data(self) -> Result<Data, String> {
        exact(self as i128).map(Data::Number)
    }
}

impl IntoData for isize {
    fn into_data(self) -> Result<Data, String> {
        exact(self as i128).map(Data::Number)
    }
}

impl<T: CanBeLeftOut> Argument for Option<T> {
    type During<'call> = Option<T::During<'call>>;
    const KIND: u32 = kind::DATA;
    const CAN_BE_REFUSED: bool = true;

    fn fits_data(data: &interface::Data) -> bool {
        data.kind == kind::NOTHING || T::fits_data(data)
    }

    unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String> {
        if data.kind == kind::NOTHING {
            return Ok(None);
        }
        // SAFETY: as above.
        unsafe { T::read_data(data).map(Some) }
    }
}

impl<T: CanBeLeftOut> Sealed for Exact<T> {}

impl<T: CanBeLeftOut> Argument for Exact<T> {
    type During<'call> = Exact<T::During<'call>>;
    // `neoc` converts a value for a kind of its own, so only plain data says what the script passed.
    const KIND: u32 = kind::DATA;
    const CAN_BE_REFUSED: bool = true;

    fn fits_data(data: &interface::Data) -> bool {
        T::fits_data(data)
    }

    unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String> {
        // SAFETY: as above.
        unsafe { T::read_data(data).map(Exact) }
    }
}

/// An `Option` of a 64-bit integer has a kind of its own, as plain data has no such numbers. `neoc` checks it before the call, so
/// it is never refused here.
macro_rules! optional_integer {
    ($($Number:ident $KIND:ident),*) => {$(
        impl Argument for Option<$Number> {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND;

            fn fits_data(_: &interface::Data) -> bool {
                false
            }

            unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String> {
                never_in_data!($Number, data)
            }

            #[inline]
            unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
                // SAFETY: as above.
                let optional = unsafe { payload.optional };
                Ok((optional.is_there != 0).then_some(optional.bits as $Number))
            }
        }

        impl Value for Option<$Number> {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND;

            fn give(value: Self::During<'_>) -> Returned {
                let optional = value.map(|value| value as u64).into();
                plain(<Self as Value>::KIND, Payload { optional })
            }
        }
    )*};
}

/// What several results with this kind have behind the parameters, of these `items`: their kinds, or their types.
const fn listed<T>(several: u32, items: &'static [T]) -> &'static [T] {
    if kind::listed_count(several) == 0 {
        &[]
    } else {
        items
    }
}

/// Tuples of single values, and an `Option` of one, which a script gets as several results or one `nil`.
macro_rules! several {
    ($($Value:ident $value:ident)*) => {
        impl<$($Value: Single),*> Sealed for ($($Value,)*) {}

        impl<$($Value: Single),*> Value for ($($Value,)*) {
            type During<'call> = ($($Value::During<'call>,)*);
            const KIND: u32 = kind::several(&[$($Value::KIND),*], false);
            const LISTED: &'static [u32] = listed(<Self as Value>::KIND, &[$($Value::KIND),*]);
            const LISTED_TYPES: &'static [Option<TypeOf>] = listed(<Self as Value>::KIND, &[$($Value::TYPE),*]);

            fn give(($($value,)*): Self::During<'_>) -> Returned {
                // Each is kept at once, so that it is freed if a later one fails or panics.
                $(let $value = Inner::of::<$Value>($value);)*
                together(<Self as Value>::KIND, [$($value),*])
            }
        }

        impl<$($Value: Single),*> Value for Option<($($Value,)*)> {
            type During<'call> = Option<($($Value::During<'call>,)*)>;
            const KIND: u32 = kind::several(&[$($Value::KIND),*], true);
            const LISTED: &'static [u32] = listed(<Self as Value>::KIND, &[$($Value::KIND),*]);
            const LISTED_TYPES: &'static [Option<TypeOf>] = listed(<Self as Value>::KIND, &[$($Value::TYPE),*]);

            fn give(value: Self::During<'_>) -> Returned {
                let Some(($($value,)*)) = value else {
                    return plain(kind::NOTHING, Payload { unsigned: 0 });
                };
                $(let $value = Inner::of::<$Value>($value);)*
                together(<Self as Value>::KIND, [$($value),*])
            }
        }
    };
}

several!(A a B b);
several!(A a B b C c);
several!(A a B b C c D d);
several!(A a B b C c D d E e);
several!(A a B b C c D d E e G g);
several!(A a B b C c D d E e G g H h);
several!(A a B b C c D d E e G g H h I i);

/// The text of plain data, if it is one.
///
/// # Safety
/// As for [`Argument::read_data`].
unsafe fn bytes_of<'call>(data: &interface::Data) -> Option<&'call [u8]> {
    // SAFETY: as above, and the kind says which field it is.
    matches!(data.kind, kind::TEXT | kind::BYTES).then(|| unsafe { data.payload.text.items() })
}

/// The items of a list. A table with only names has none, as `luau-vm` reads it.
///
/// # Safety
/// As for [`Argument::read_data`].
unsafe fn items_of<'call>(data: &interface::Data) -> Result<&'call [interface::Data], String> {
    match data.kind {
        // SAFETY: as above, and the kind says which field it is.
        kind::LIST => Ok(unsafe { data.payload.list.items() }),
        kind::MAP => Ok(&[]),
        _ => Err(expected("table", data)),
    }
}

impl Argument for &str {
    type During<'call> = &'call str;
    const KIND: u32 = kind::TEXT;

    fn fits_data(data: &interface::Data) -> bool {
        matches!(data.kind, kind::TEXT | kind::BYTES)
    }

    unsafe fn read_data<'call>(data: &interface::Data) -> Result<&'call str, String> {
        // SAFETY: as above.
        let bytes = unsafe { bytes_of(data) }.ok_or_else(|| expected("string", data))?;
        str::from_utf8(bytes).map_err(|_| "UTF-8 text expected".to_owned())
    }

    #[inline]
    unsafe fn read<'call>(payload: &Payload) -> Result<&'call str, String> {
        // SAFETY: as above, and a text is UTF-8.
        Ok(unsafe { str::from_utf8_unchecked(payload.text.items()) })
    }
}

impl Argument for &[u8] {
    type During<'call> = &'call [u8];
    const KIND: u32 = kind::BYTES;

    fn fits_data(data: &interface::Data) -> bool {
        matches!(data.kind, kind::TEXT | kind::BYTES)
    }

    unsafe fn read_data<'call>(data: &interface::Data) -> Result<&'call [u8], String> {
        // SAFETY: as above.
        unsafe { bytes_of(data) }.ok_or_else(|| expected("string", data))
    }

    #[inline]
    unsafe fn read<'call>(payload: &Payload) -> Result<&'call [u8], String> {
        // SAFETY: as above.
        Ok(unsafe { payload.text.items() })
    }
}

/// Lists of texts, with the words of `luau-vm` for a wrong item.
macro_rules! list_of_texts {
    ($($Text:ty, $read:expr);*) => {$(
        impl Sealed for Vec<&$Text> {}

        impl Argument for Vec<&$Text> {
            type During<'call> = Vec<&'call $Text>;
            const KIND: u32 = kind::DATA;
            const CAN_BE_REFUSED: bool = true;

            fn fits_data(data: &interface::Data) -> bool {
                matches!(data.kind, kind::LIST | kind::MAP)
            }

            unsafe fn read_data<'call>(
                data: &interface::Data,
            ) -> Result<Self::During<'call>, String> {
                // SAFETY: as above.
                let items = unsafe { items_of(data) }?.iter().zip(1..);
                items
                    .map(|(item, place): (_, usize)| {
                        // SAFETY: as above.
                        let bytes = unsafe { bytes_of(item) }.ok_or_else(|| {
                            format!("string expected at {place}, got {}", type_of(item))
                        })?;
                        $read(bytes).ok_or_else(|| format!("UTF-8 text expected at {place}"))
                    })
                    .collect()
            }
        }
    )*};
}

list_of_texts!(str, |bytes| str::from_utf8(bytes).ok(); [u8], Some);

macro_rules! borrowed_text {
    ($($Text:ty, $KIND:ident);*) => {$(
        impl Sealed for &$Text {}

        impl Value for &$Text {
            type During<'call> = &'call $Text;
            const KIND: u32 = kind::$KIND;

            fn give(value: Self::During<'_>) -> Returned {
                // It comes from an argument, which is there as long as the result, or is there forever.
                let text = List::new(value.as_ref());
                plain(<Self as Value>::KIND, Payload { text })
            }
        }
    )*};
}

borrowed_text!(str, TEXT; [u8], BYTES);

/// One text alone, and several as a table.
macro_rules! owned_text {
    ($($Text:ty, $KIND:ident, $KIND_OF_LIST:ident);*) => {$(
        impl Sealed for $Text {}

        impl Value for $Text {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND;

            fn give(value: Self::During<'_>) -> Returned {
                give_text(<Self as Value>::KIND, value)
            }
        }

        impl Sealed for Vec<$Text> {}

        impl Value for Vec<$Text> {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND_OF_LIST;

            fn give(values: Self::During<'_>) -> Returned {
                give_texts(<Self as Value>::KIND, values)
            }
        }
    )*};
}

owned_text!(String, TEXT, LIST_OF_TEXT; Vec<u8>, BYTES, LIST_OF_BYTES);

impl Sealed for bool {}

impl Argument for bool {
    type During<'call> = Self;
    const KIND: u32 = kind::BOOL;

    fn fits_data(data: &interface::Data) -> bool {
        data.kind == kind::BOOL
    }

    unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String> {
        if data.kind != kind::BOOL {
            return Err(expected("boolean", data));
        }
        // SAFETY: the kind says which field it is.
        Ok(unsafe { data.payload.unsigned != 0 })
    }

    #[inline]
    unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
        // SAFETY: as above.
        Ok(unsafe { payload.unsigned != 0 })
    }
}

impl Value for bool {
    type During<'call> = Self;
    const KIND: u32 = kind::BOOL;

    fn give(value: Self::During<'_>) -> Returned {
        let unsigned = value.into();
        plain(<Self as Value>::KIND, Payload { unsigned })
    }
}

impl Sealed for () {}

impl Value for () {
    type During<'call> = ();
    const KIND: u32 = kind::NOTHING;

    fn give((): Self::During<'_>) -> Returned {
        plain(<Self as Value>::KIND, Payload { unsigned: 0 })
    }
}

macro_rules! number {
    ($($Number:ident $KIND:ident $field:ident $from_data:ident),*) => {$(
        impl Sealed for $Number {}

        impl Argument for $Number {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND;

            fn fits_data(data: &interface::Data) -> bool {
                data.kind == kind::F64
            }

            unsafe fn read_data<'call>(data: &interface::Data) -> Result<Self::During<'call>, String> {
                $from_data!($Number, data)
            }

            #[inline]
            unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
                // SAFETY: as above. `neoc` has checked that it is in range.
                Ok(unsafe { payload.$field as Self })
            }
        }

        impl Value for $Number {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND;

            fn give(value: Self::During<'_>) -> Returned {
                plain(<Self as Value>::KIND, Payload { $field: value as _ })
            }
        }
    )*};
}

fn number_of(data: &interface::Data) -> Result<f64, String> {
    if data.kind != kind::F64 {
        return Err(expected("number", data));
    }
    // SAFETY: the kind says which field it is.
    Ok(unsafe { data.payload.number })
}

macro_rules! any_number {
    ($Number:ident, $data:ident) => {
        number_of($data)
    };
}

macro_rules! whole_number {
    ($Number:ident, $data:ident) => {{
        let number = number_of($data)?;
        let whole = number as $Number;
        if f64::from(whole) != number {
            return Err(wrong_number($Number::MIN.into(), $Number::MAX.into()));
        }
        Ok(whole)
    }};
}

/// A length or a position, with the limits of `luau-vm`.
macro_rules! position {
    ($Number:ident, $data:ident) => {{
        let number = number_of($data)?;
        let min = ($Number::MIN as i128).max(-LARGEST_EXACT);
        let is_in_range =
            number.fract() == 0.0 && (min..=LARGEST_EXACT).contains(&(number as i128));
        let whole = is_in_range.then(|| $Number::try_from(number as i128).ok());
        whole
            .flatten()
            .ok_or_else(|| wrong_number(min, LARGEST_EXACT))
    }};
}

/// Plain data has no such numbers. An `Either` that would take one as plain data does not compile.
macro_rules! never_in_data {
    ($Number:ident, $data:ident) => {{
        let _ = $data;
        unreachable!("no 64-bit integer is read from plain data")
    }};
}

#[cold]
fn wrong_number(min: i128, max: i128) -> String {
    format!("whole number from {min} to {max} expected")
}

number!(
    f64 F64 number any_number,
    u8 U8 unsigned whole_number, u16 U16 unsigned whole_number, u32 U32 unsigned whole_number,
    u64 U64 unsigned never_in_data, usize USIZE unsigned position,
    i8 I8 signed whole_number, i16 I16 signed whole_number, i32 I32 signed whole_number,
    i64 I64 signed never_in_data, isize ISIZE signed position
);

macro_rules! can_be_left_out {
    ($($Type:ty),*) => {$(
        impl CanBeLeftOut for $Type {}
    )*};
}

optional_integer!(u64 OPTIONAL_U64, i64 OPTIONAL_I64);

macro_rules! single {
    ($($Type:ty),*) => {$(
        impl Single for $Type {}
    )*};
}

single!(
    f64,
    bool,
    &str,
    &[u8],
    String,
    Vec<u8>,
    Vec<String>,
    Vec<Vec<u8>>,
    Data,
    u8,
    u16,
    u32,
    u64,
    usize,
    i8,
    i16,
    i32,
    i64,
    isize
);

impl<T: Single> Single for Option<T> where Option<T>: Value {}

can_be_left_out!(
    f64,
    bool,
    &str,
    &[u8],
    u8,
    u16,
    u32,
    usize,
    i8,
    i16,
    i32,
    isize,
    Vec<&str>,
    Vec<&[u8]>
);

impl<T: Value> Outcome for T {
    type During<'call> = T::During<'call>;
    const KIND: u32 = <T as Value>::KIND;
    const TYPE: Option<TypeOf> = <T as Value>::TYPE;
    const LISTED: &'static [u32] = <T as Value>::LISTED;
    const LISTED_TYPES: &'static [Option<TypeOf>] = <T as Value>::LISTED_TYPES;

    fn give(value: T::During<'_>) -> Returned {
        T::give(value)
    }
}

impl<T: Value, E: ErrorCode> Sealed for Result<T, E> {}

impl<T: Value, E: ErrorCode> Outcome for Result<T, E> {
    type During<'call> = Result<T::During<'call>, E>;
    const KIND: u32 = T::KIND;
    const TYPE: Option<TypeOf> = T::TYPE;
    const LISTED: &'static [u32] = T::LISTED;
    const LISTED_TYPES: &'static [Option<TypeOf>] = T::LISTED_TYPES;

    fn give(result: Result<T::During<'_>, E>) -> Returned {
        let error = match result {
            Ok(value) => return T::give(value),
            Err(error) => error,
        };
        let (code, message) = (error.code().to_owned(), error.to_string());
        // It can panic, and nothing would free what `give_error` has made.
        drop(error);
        give_error(code, message)
    }
}

#[cfg(test)]
mod tests;
