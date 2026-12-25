//! What lets [`Vm::offer`](crate::Vm::offer) take an ordinary Rust function.
//!
//! All of it is safe code on top of [`State`]. A Luau error must not reach `catch_unwind`, which
//! would end the process, so only the function itself runs in there, and what it returns is made
//! ready there. Reading arguments, returning and raising, which can all raise, happen outside.

use std::{
    any::Any,
    collections::HashMap,
    ffi::c_int,
    fmt::Display,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    pin::pin,
    str,
};

use crate::{
    integer::{Kind, whole},
    schedule::{Call, Finish},
    state::{Returned, State},
};

/// An error with a code, so that scripts need not match its text to know what failed.
///
/// A script gets a table with `code` and `message`, and `tostring` puts the place in the script
/// before the message. An error of another crate gets its code from a [`Coded`](crate::Coded).
pub trait ErrorCode: Display {
    fn code(&self) -> &str;
}

/// A function that takes these `Arguments`, a tuple, and returns an `R`, in a call as long as
/// `'call`. One that is a `Function` for every such lifetime cannot keep what it borrows.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as it is",
    note = "it can take up to 8 arguments: `f64`, `bool`, `&str`, `&[u8]`, whole numbers of up to 64 \
            bits, a `Vec` of `&str` or `&[u8]`, and an `Option` of one of these",
    note = "it can return `()`, `f64`, `bool`, `String`, `Vec<u8>`, a `&str` or `&[u8]` from its \
            arguments, whole numbers of up to 64 bits, a `Vec` of `String` or `Vec<u8>`, an \
            `Option` of one of these but `()`, a tuple of two to eight of them, or a `Result` of one \
            of all these and an error with a `luau_vm::ErrorCode`",
    note = "a closure must name the types of its arguments, and cannot return a borrowed text: only a `fn` can"
)]
pub trait Function<'call, Arguments, R> {
    /// As in the [`Value`] it returns.
    const NEEDS_INTEGER_TYPES: bool;

    /// How well what the script passed is what this function takes.
    fn fit(state: &State<'call>) -> Fit;

    fn call(&self, state: State<'call>) -> Returned<'call>;
}

/// An `async` function that takes these `Arguments`, a tuple, and returns an `R`.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as an async function",
    note = "it can take and return what other functions can, except that what it returns cannot borrow from its arguments"
)]
pub trait AsyncFunction<Arguments, R> {
    /// As in the [`Value`] it returns.
    const NEEDS_INTEGER_TYPES: bool;

    /// Reads the arguments. The function itself runs when the call is polled for the first time.
    fn start(&self, state: &State<'_>) -> Call;
}

/// The later, the better.
#[derive(PartialEq, PartialOrd)]
pub enum Fit {
    OtherKinds,
    /// The kinds are right, and there are more arguments than the function takes.
    WithMore,
    /// The kinds and the count are right. A value can still be one that the type does not have, such as 1.5 for a `u8`.
    Exact,
}

/// A type that a function can take.
pub trait Argument {
    /// The same type, borrowed for one call.
    type During<'call>;

    /// The same type, for as long as an async function runs.
    type Kept: 'static;

    fn keep(argument: Self::During<'_>) -> Self::Kept;

    fn lend(kept: &Self::Kept) -> Self::During<'_>;

    /// Whether this is the kind of value that the type is for. Unlike `read`, it does not take a text for a
    /// number, or a number for a text.
    fn fits(state: &State<'_>, argument: c_int) -> bool;

    /// Raises an error in the script if it passed something else.
    fn read<'call>(state: &State<'call>, argument: c_int) -> Self::During<'call>;
}

/// A type that a function can return, or that can be in the `Ok` of its `Result`.
pub trait Value {
    /// The same type, borrowed from the arguments of one call. Dropping it must not panic, because
    /// that happens outside `catch_unwind`.
    type During<'call>;

    /// Whether the VM must know the script types `u64` and `i64`, because `give` returns one.
    const NEEDS_INTEGER_TYPES: bool = false;

    fn give<'call>(value: Self::During<'call>, state: State<'call>) -> Returned<'call>;
}

/// A [`Value`] that is exactly one value in a script, so that it can have a place among others, or
/// be `nil` instead.
pub trait Single: Value {}

/// What a function returns: a [`Value`], or a `Result` with one.
pub trait Outcome {
    type During<'call>;
    type Value: Value;

    /// Runs where a panic is caught, and leaves nothing behind whose destructor could panic.
    fn into_result(outcome: Self::During<'_>) -> Result<During<'_, Self::Value>, Failure>;
}

/// An [`Outcome`] that borrows nothing, so that it can wait until the script takes it.
pub trait OwnedOutcome:
    for<'call> Outcome<During<'call> = Self, Value: Value<During<'call> = Self::Value>> + 'static
{
}

impl<R> OwnedOutcome for R where
    R: for<'call> Outcome<During<'call> = R, Value: Value<During<'call> = R::Value>> + 'static
{
}

type During<'call, V> = <V as Value>::During<'call>;

/// What is left of an error when only its texts are needed.
pub struct Failure {
    code: String,
    message: String,
}

// Without arguments there is nothing to borrow from. The compiler cannot tell the two `Fn` of the
// other functions apart here.
impl<'call, F, R> Function<'call, (), R> for F
where
    F: Fn() -> R,
    R: Outcome<During<'call> = R>,
{
    const NEEDS_INTEGER_TYPES: bool = R::Value::NEEDS_INTEGER_TYPES;

    #[inline]
    fn fit(state: &State<'call>) -> Fit {
        fit_of_count(state, 0)
    }

    #[inline]
    fn call(&self, state: State<'call>) -> Returned<'call> {
        call_and_deliver::<R>(state, self)
    }
}

/// Where all kinds are right.
#[inline]
fn fit_of_count(state: &State<'_>, taken: c_int) -> Fit {
    if state.argument_count() > taken {
        Fit::WithMore
    } else {
        Fit::Exact
    }
}

/// Two functions with one name, for a Rust function whose caller chooses a type. A script gets the one whose
/// arguments are of the kinds that it passed: numbers, integers, texts, or `true` and `false`. If both are, it gets
/// the one that takes them all, and otherwise the first. If neither is, the first one gets them, as if it were
/// alone. Only the kinds count: a number that does not fit into the type of the one it gets is an error, also if the
/// other one could take it. For more than two, one of them is an `Either` too.
///
/// ```
/// use luau_vm::{Either, Vm};
///
/// let mut vm = Vm::new()?;
/// vm.offer(c"double", Either(|number: f64| number * 2.0, |text: &str| text.repeat(2)))?;
/// vm.run(c"=example", br#"assert(double(4) == 8 and double("4") == "44")"#)?;
/// # Ok::<(), luau_vm::Error>(())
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
    const NEEDS_INTEGER_TYPES: bool = A::NEEDS_INTEGER_TYPES || B::NEEDS_INTEGER_TYPES;

    #[inline]
    fn fit(state: &State<'call>) -> Fit {
        let (a, b) = (A::fit(state), B::fit(state));
        if b > a { b } else { a }
    }

    #[inline]
    fn call(&self, state: State<'call>) -> Returned<'call> {
        if B::fit(&state) > A::fit(&state) {
            self.1.call(state)
        } else {
            self.0.call(state)
        }
    }
}

macro_rules! function {
    ($($Argument:ident $index:literal),*) => {
        impl<'call, F, R, $($Argument),*> Function<'call, ($($Argument,)*), R> for F
        where
            // The first tells the types from the function, the second is what is called.
            F: Fn($($Argument),*) -> R + Fn($($Argument::During<'call>),*) -> R::During<'call>,
            $($Argument: Argument,)*
            R: Outcome,
        {
            const NEEDS_INTEGER_TYPES: bool = R::Value::NEEDS_INTEGER_TYPES;

            #[inline]
            fn fit(state: &State<'call>) -> Fit {
                if $($Argument::fits(state, $index))&&* {
                    fit_of_count(state, [$($index),*].len() as c_int)
                } else {
                    Fit::OtherKinds
                }
            }

            #[inline]
            #[allow(non_snake_case)]
            fn call(&self, state: State<'call>) -> Returned<'call> {
                $(let $Argument = $Argument::read(&state, $index);)*
                call_and_deliver::<R>(state, move || self($($Argument),*))
            }
        }
    };
}

impl<F, R> AsyncFunction<(), R> for F
where
    F: AsyncFn() -> R + Copy + 'static,
    R: OwnedOutcome,
{
    const NEEDS_INTEGER_TYPES: bool = R::Value::NEEDS_INTEGER_TYPES;

    fn start(&self, _: &State<'_>) -> Call {
        let function = *self;
        finish_later(async move { function().await })
    }
}

macro_rules! async_function {
    ($($Argument:ident $index:literal),*) => {
        impl<F, R, $($Argument),*> AsyncFunction<($($Argument,)*), R> for F
        where
            // As for the other functions.
            F: AsyncFn($($Argument),*) -> R + for<'call> AsyncFn($($Argument::During<'call>),*) -> R + Copy + 'static,
            $($Argument: Argument,)*
            R: OwnedOutcome,
        {
            const NEEDS_INTEGER_TYPES: bool = R::Value::NEEDS_INTEGER_TYPES;

            #[allow(non_snake_case)]
            fn start(&self, state: &State<'_>) -> Call {
                let function = *self;
                $(let $Argument = $Argument::keep($Argument::read(state, $index));)*
                finish_later(async move { function($($Argument::lend(&$Argument)),*).await })
            }
        }
    };
}

fn finish_later<R>(call: impl Future<Output = R> + 'static) -> Call
where
    R: OwnedOutcome,
{
    Box::pin(async move {
        // The script may drop this without looking at it, so nothing in it may panic then.
        let result = catch_panic(async { R::into_result(call.await) })
            .await
            .map_err(message_of);
        let finish: Finish = Box::new(move |state| match result {
            Ok(result) => deliver::<R::Value>(result, state),
            Err(message) => raise_panic(&state, &message),
        });
        finish
    })
}

macro_rules! functions {
    ($($Argument:ident $index:literal),*) => {
        function!($($Argument $index),*);
        async_function!($($Argument $index),*);
    };
}

functions!(A 1);
functions!(A 1, B 2);
functions!(A 1, B 2, C 3);
functions!(A 1, B 2, C 3, D 4);
functions!(A 1, B 2, C 3, D 4, E 5);
functions!(A 1, B 2, C 3, D 4, E 5, G 6);
functions!(A 1, B 2, C 3, D 4, E 5, G 6, H 7);
functions!(A 1, B 2, C 3, D 4, E 5, G 6, H 7, I 8);

#[inline]
fn call_and_deliver<'call, R: Outcome>(
    state: State<'call>,
    function: impl FnOnce() -> R::During<'call>,
) -> Returned<'call> {
    // Unwind safe: `function` owns or borrows nothing that is used again after a panic.
    match catch_unwind(AssertUnwindSafe(|| R::into_result(function()))) {
        Ok(result) => deliver::<R::Value>(result, state),
        Err(panic) => raise_panic(&state, &message_of(panic)),
    }
}

#[inline]
fn deliver<'call, V: Value>(
    result: Result<V::During<'call>, Failure>,
    state: State<'call>,
) -> Returned<'call> {
    match result {
        Ok(value) => V::give(value, state),
        Err(failure) => state.raise_with_code(&failure.code, &failure.message),
    }
}

#[cold]
fn raise_panic(state: &State<'_>, message: &str) -> ! {
    state.raise(&format!("{}: {message}", state.function_name()))
}

type Panic = Box<dyn Any + Send>;

/// Runs a future to its end, or to its panic.
async fn catch_panic<T>(future: impl Future<Output = T>) -> Result<T, Panic> {
    let mut future = pin!(future);
    std::future::poll_fn(|context| {
        // Unwind safe: after a panic, the future is only dropped.
        match catch_unwind(AssertUnwindSafe(|| future.as_mut().poll(context))) {
            Ok(poll) => poll.map(Ok),
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    })
    .await
}

/// What a function said when it panicked.
#[cold]
fn message_of(panic: Panic) -> String {
    let said = panic
        .downcast_ref::<&str>()
        .copied()
        .or(panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panicked")
        .to_owned();
    // What a function panics with can panic again when dropped. Then that is not dropped.
    if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(panic))) {
        mem::forget(again);
    }
    said
}

/// For what is copied, so it does not matter how long something is borrowed.
macro_rules! copied {
    ($Type:ident) => {
        type During<'call> = $Type;
        type Kept = $Type;

        fn keep(argument: $Type) -> $Type {
            argument
        }

        fn lend(kept: &$Type) -> $Type {
            *kept
        }
    };
}

impl Argument for f64 {
    copied!(f64);

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_number(argument)
    }

    #[inline]
    fn read(state: &State<'_>, argument: c_int) -> f64 {
        state.number(argument)
    }
}

impl Argument for bool {
    copied!(bool);

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_boolean(argument)
    }

    #[inline]
    fn read(state: &State<'_>, argument: c_int) -> bool {
        state.boolean(argument)
    }
}

impl Argument for &str {
    type During<'call> = &'call str;
    type Kept = String;

    fn keep(argument: &str) -> String {
        argument.to_owned()
    }

    fn lend(kept: &String) -> &str {
        kept
    }

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_text(argument)
    }

    #[inline]
    fn read<'call>(state: &State<'call>, argument: c_int) -> &'call str {
        str::from_utf8(state.text(argument))
            .unwrap_or_else(|_| state.refuse(argument, "UTF-8 text expected"))
    }
}

impl Argument for &[u8] {
    type During<'call> = &'call [u8];
    type Kept = Vec<u8>;

    fn keep(argument: &[u8]) -> Vec<u8> {
        argument.to_owned()
    }

    fn lend(kept: &Vec<u8>) -> &[u8] {
        kept
    }

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_text(argument)
    }

    #[inline]
    fn read<'call>(state: &State<'call>, argument: c_int) -> &'call [u8] {
        state.text(argument)
    }
}

impl Argument for Vec<&[u8]> {
    type During<'call> = Vec<&'call [u8]>;
    type Kept = Vec<Vec<u8>>;

    fn keep(argument: Vec<&[u8]>) -> Vec<Vec<u8>> {
        argument.into_iter().map(<[u8]>::to_owned).collect()
    }

    fn lend(kept: &Vec<Vec<u8>>) -> Vec<&[u8]> {
        kept.iter().map(Vec::<u8>::as_slice).collect()
    }

    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_table(argument)
    }

    fn read<'call>(state: &State<'call>, argument: c_int) -> Vec<&'call [u8]> {
        state.texts(argument)
    }
}

impl Argument for Vec<&str> {
    type During<'call> = Vec<&'call str>;
    type Kept = Vec<String>;

    fn keep(argument: Vec<&str>) -> Vec<String> {
        argument.into_iter().map(<str>::to_owned).collect()
    }

    fn lend(kept: &Vec<String>) -> Vec<&str> {
        kept.iter().map(String::as_str).collect()
    }

    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_table(argument)
    }

    fn read<'call>(state: &State<'call>, argument: c_int) -> Vec<&'call str> {
        /// Checking such a text again takes no longer than looking it up.
        const SHORT: usize = 256;

        // A table can name the same text at each place, and to check a long one so often would take hours.
        let mut known_texts: HashMap<_, Option<&'call str>> = HashMap::new();
        let mut result = Vec::new();
        for (place, text) in (1..).zip(state.texts(argument)) {
            let check = || str::from_utf8(text).ok();
            let valid = if text.len() <= SHORT {
                check()
            } else {
                *known_texts.entry(text.as_ptr()).or_insert_with(check)
            };
            let Some(text) = valid else {
                state.refuse(argument, &format!("UTF-8 text expected at {place}"));
            };
            result.push(text);
        }
        result
    }
}

/// What a script can leave out.
impl<T: Argument> Argument for Option<T> {
    type During<'call> = Option<T::During<'call>>;
    type Kept = Option<T::Kept>;

    fn keep(argument: Option<T::During<'_>>) -> Option<T::Kept> {
        argument.map(T::keep)
    }

    fn lend(kept: &Option<T::Kept>) -> Option<T::During<'_>> {
        kept.as_ref().map(T::lend)
    }

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_missing(argument) || T::fits(state, argument)
    }

    #[inline]
    fn read<'call>(state: &State<'call>, argument: c_int) -> Option<T::During<'call>> {
        (!state.is_missing(argument)).then(|| T::read(state, argument))
    }
}

impl Single for f64 {}

impl Value for f64 {
    type During<'call> = f64;

    #[inline]
    fn give<'call>(value: f64, state: State<'call>) -> Returned<'call> {
        state.return_number(value)
    }
}

impl Single for bool {}

impl Value for bool {
    type During<'call> = bool;

    #[inline]
    fn give<'call>(value: bool, state: State<'call>) -> Returned<'call> {
        state.return_boolean(value)
    }
}

/// Texts, which are bytes in scripts and need not be UTF-8: one alone, and several as a table.
macro_rules! owned_text {
    ($($Text:ty),*) => {$(
        impl Single for $Text {}

        impl Value for $Text {
            type During<'call> = $Text;

            #[inline]
            fn give<'call>(value: $Text, state: State<'call>) -> Returned<'call> {
                state.return_text(value.as_ref())
            }
        }

        impl Single for Vec<$Text> {}

        impl Value for Vec<$Text> {
            type During<'call> = Vec<$Text>;

            fn give<'call>(values: Vec<$Text>, state: State<'call>) -> Returned<'call> {
                state.return_texts(&values)
            }
        }
    )*};
}

owned_text!(String, Vec<u8>);

/// Texts that a function borrows from its arguments.
macro_rules! borrowed_text {
    ($($Text:ty),*) => {$(
        impl Single for &$Text {}

        impl Value for &$Text {
            type During<'call> = &'call $Text;

            #[inline]
            fn give<'call>(value: &'call $Text, state: State<'call>) -> Returned<'call> {
                state.return_text(value.as_ref())
            }
        }
    )*};
}

borrowed_text!(str, [u8]);

impl Value for () {
    type During<'call> = ();

    #[inline]
    fn give<'call>((): (), state: State<'call>) -> Returned<'call> {
        state.return_nothing()
    }
}

impl<T: Single> Single for Option<T> {}

impl<T: Single> Value for Option<T> {
    type During<'call> = Option<T::During<'call>>;
    const NEEDS_INTEGER_TYPES: bool = T::NEEDS_INTEGER_TYPES;

    #[inline]
    fn give<'call>(value: Option<T::During<'call>>, state: State<'call>) -> Returned<'call> {
        match value {
            Some(value) => T::give(value, state),
            None => state.return_nil(),
        }
    }
}

/// Several results, as Luau's own functions give them. A call has room for eight with ease.
macro_rules! several {
    ($First:ident $first:ident, $($Next:ident $next:ident),+) => {
        impl<$First: Single, $($Next: Single),+> Value for ($First, $($Next),+) {
            type During<'call> = ($First::During<'call>, $($Next::During<'call>),+);
            const NEEDS_INTEGER_TYPES: bool =
                $First::NEEDS_INTEGER_TYPES $(|| $Next::NEEDS_INTEGER_TYPES)+;

            #[inline]
            fn give<'call>(
                ($first, $($next),+): Self::During<'call>,
                state: State<'call>,
            ) -> Returned<'call> {
                let give = |state| $First::give($first, state);
                $(let give = |state: State<'call>| {
                    state.return_both(give, |state| $Next::give($next, state))
                };)+
                give(state)
            }
        }
    };
}

several!(A a, B b);
several!(A a, B b, C c);
several!(A a, B b, C c, D d);
several!(A a, B b, C c, D d, E e);
several!(A a, B b, C c, D d, E e, G g);
several!(A a, B b, C c, D d, E e, G g, H h);
several!(A a, B b, C c, D d, E e, G g, H h, I i);

#[cold]
fn refuse_number(state: &State<'_>, argument: c_int, min: i128, max: i128) -> ! {
    let expected = format!("whole number from {min} to {max} expected");
    state.refuse(argument, &expected)
}

/// Whole numbers that `f64` holds exactly.
macro_rules! whole_number {
    ($($Number:ident)*) => {$(
        impl Argument for $Number {
            copied!($Number);

            #[inline]
            fn fits(state: &State<'_>, argument: c_int) -> bool {
                state.is_number(argument)
            }

            #[inline]
            fn read(state: &State<'_>, argument: c_int) -> $Number {
                let number = state.number(argument);
                let whole = number as $Number;
                if f64::from(whole) != number {
                    refuse_number(state, argument, $Number::MIN.into(), $Number::MAX.into())
                }
                whole
            }
        }

        impl Single for $Number {}

        impl Value for $Number {
            type During<'call> = $Number;

            #[inline]
            fn give(value: $Number, state: State<'_>) -> Returned<'_> {
                state.return_number(value.into())
            }
        }
    )*};
}

whole_number!(i8 i16 i32 u8 u16 u32);

/// Whole numbers that have types of their own in scripts.
macro_rules! integer {
    ($($Number:ident $kind:expr),*) => {$(
        impl Argument for $Number {
            copied!($Number);

            #[inline]
            fn fits(state: &State<'_>, argument: c_int) -> bool {
                state.is_number(argument) || state.integer_of($kind, argument).is_some()
            }

            #[inline]
            fn read(state: &State<'_>, argument: c_int) -> $Number {
                let value = match state.integer_of($kind, argument) {
                    Some(integer) => integer.value(),
                    None => read_number_as($kind, state, argument),
                };
                // Both are in range.
                value as $Number
            }
        }

        impl Single for $Number {}

        impl Value for $Number {
            type During<'call> = $Number;
            const NEEDS_INTEGER_TYPES: bool = true;

            #[inline]
            fn give(value: $Number, state: State<'_>) -> Returned<'_> {
                state.return_integer(value.into())
            }
        }
    )*};
}

integer!(i64 Kind::I64, u64 Kind::U64);

/// Takes a whole number for an integer, if it is in range. Inlined, it would make every
/// call with an integer slower.
#[inline(never)]
fn read_number_as(kind: Kind, state: &State<'_>, argument: c_int) -> i128 {
    let Some(number) = state.number_only(argument) else {
        state.refuse_type(argument, kind.name())
    };
    whole(number)
        .filter(|value| kind.range().contains(value))
        .unwrap_or_else(|| {
            let (min, max) = kind.range().into_inner();
            refuse_number(state, argument, min, max)
        })
}

/// Up to here, an `f64` holds every whole number.
const LARGEST_EXACT: i128 = 1 << 53;

/// Lengths and positions, which are numbers in scripts as well.
macro_rules! position {
    ($($Number:ident)*) => {$(
        impl Argument for $Number {
            copied!($Number);

            #[inline]
            fn fits(state: &State<'_>, argument: c_int) -> bool {
                state.is_number(argument)
            }

            #[inline]
            fn read(state: &State<'_>, argument: c_int) -> $Number {
                let min = ($Number::MIN as i128).max(-LARGEST_EXACT);
                whole(state.number(argument))
                    .filter(|value| (min..=LARGEST_EXACT).contains(value))
                    .and_then(|value| value.try_into().ok())
                    .unwrap_or_else(|| refuse_number(state, argument, min, LARGEST_EXACT))
            }
        }

        impl Single for $Number {}

        impl Value for $Number {
            type During<'call> = $Number;

            #[inline]
            fn give(value: $Number, state: State<'_>) -> Returned<'_> {
                if !(-LARGEST_EXACT..=LARGEST_EXACT).contains(&(value as i128)) {
                    let name = state.function_name();
                    state.raise(&format!("result of '{name}' is beyond 2^53: {value}"))
                }
                state.return_number(value as f64)
            }
        }
    )*};
}

position!(isize usize);

impl<T: Value> Outcome for T {
    type During<'call> = T::During<'call>;
    type Value = T;

    #[inline]
    fn into_result(value: T::During<'_>) -> Result<T::During<'_>, Failure> {
        Ok(value)
    }
}

impl<T: Value, E: ErrorCode> Outcome for Result<T, E> {
    type During<'call> = Result<T::During<'call>, E>;
    type Value = T;

    #[inline]
    fn into_result(result: Result<T::During<'_>, E>) -> Result<T::During<'_>, Failure> {
        result.map_err(|error| Failure {
            code: error.code().to_owned(),
            message: error.to_string(),
        })
    }
}
