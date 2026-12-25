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
    str,
};

use crate::{
    integer::{Kind, whole},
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
            bits, a `Vec` of `&str` or `&[u8]`, of a type of your own `&T`, `&mut T` or \
            `luau_vm::Object<T>`, and an `Option` of one of these",
    note = "a single value it can return is `f64`, `bool`, `String`, `Vec<u8>`, a `&str` or `&[u8]` from its \
            arguments, a whole number of up to 64 bits, a `Vec` of `String` or `Vec<u8>`, an `Object`, or an \
            `Option` of one of these",
    note = "it can return a single value, `()`, a tuple of two to eight single values, or a `Result` of one of \
            these and an error with a `luau_vm::ErrorCode`",
    note = "a closure must name the types of its arguments, and cannot return a borrowed text: only a `fn` can"
)]
pub trait Function<'call, A: Arguments, R> {
    /// As in the [`Value`] it returns.
    const NEEDS_INTEGER_TYPES: bool;

    fn call(&self, held: &'call mut A::Held<'_>, state: State<'call>) -> Returned<'call>;
}

/// The arguments of a function, as a tuple, or of both functions of an [`Either`].
pub trait Arguments {
    /// What they are read from while the function runs.
    type Held<'state>;

    /// How well what the script passed is what the function takes.
    fn fit(state: &State<'_>) -> Fit;

    /// Raises an error in the script if it passed something else.
    fn hold<'state>(state: &State<'state>) -> Self::Held<'state>;
}

/// Reads the arguments, and calls the function.
#[inline]
pub(crate) fn call<'state, F, A, R>(function: &F, state: State<'state>) -> Returned<'state>
where
    F: for<'call> Function<'call, A, R>,
    A: Arguments,
{
    let held = A::hold(&state);
    state.call_with(held, |held, state| function.call(held, state))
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

    /// Whether this is the kind of value that the type is for. Unlike `read`, it does not take a text for a
    /// number, or a number for a text.
    fn fits(state: &State<'_>, argument: c_int) -> bool;

    /// What the function borrows the argument from.
    type Held<'state>;

    /// Raises an error in the script if it passed something else.
    fn hold<'state>(state: &State<'state>, argument: c_int) -> Self::Held<'state>;

    /// Called once, when all arguments are held, so that none of them can be a wrong one any more.
    fn lend<'call>(held: &'call mut Self::Held<'_>) -> Self::During<'call>;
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
    fn call(&self, (): &'call mut (), state: State<'call>) -> Returned<'call> {
        return_or_raise::<R>(state, self)
    }
}

impl Arguments for () {
    type Held<'state> = ();

    #[inline]
    fn fit(state: &State<'_>) -> Fit {
        fit_of_count(state, 0)
    }

    #[inline]
    fn hold(_: &State<'_>) {}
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
    ArgumentsOfA: Arguments,
    ArgumentsOfB: Arguments,
{
    const NEEDS_INTEGER_TYPES: bool = A::NEEDS_INTEGER_TYPES || B::NEEDS_INTEGER_TYPES;

    #[inline]
    fn call(
        &self,
        held: &'call mut OneOf<ArgumentsOfA::Held<'_>, ArgumentsOfB::Held<'_>>,
        state: State<'call>,
    ) -> Returned<'call> {
        match held {
            OneOf::A(held) => self.0.call(held, state),
            OneOf::B(held) => self.1.call(held, state),
        }
    }
}

/// The arguments for one of two functions.
pub enum OneOf<A, B> {
    A(A),
    B(B),
}

impl<A: Arguments, B: Arguments> Arguments for Either<A, B> {
    type Held<'state> = OneOf<A::Held<'state>, B::Held<'state>>;

    #[inline]
    fn fit(state: &State<'_>) -> Fit {
        let (a, b) = (A::fit(state), B::fit(state));
        if b > a { b } else { a }
    }

    #[inline]
    fn hold<'state>(state: &State<'state>) -> Self::Held<'state> {
        if B::fit(state) > A::fit(state) {
            OneOf::B(B::hold(state))
        } else {
            OneOf::A(A::hold(state))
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
            #[allow(non_snake_case)]
            fn call(
                &self,
                ($($Argument,)*): &'call mut ($($Argument::Held<'_>,)*),
                state: State<'call>,
            ) -> Returned<'call> {
                $(let $Argument = $Argument::lend($Argument);)*
                return_or_raise::<R>(state, move || self($($Argument),*))
            }
        }

        impl<$($Argument: Argument),*> Arguments for ($($Argument,)*) {
            type Held<'state> = ($($Argument::Held<'state>,)*);

            #[inline]
            fn fit(state: &State<'_>) -> Fit {
                if $($Argument::fits(state, $index))&&* {
                    fit_of_count(state, [$($index),*].len() as c_int)
                } else {
                    Fit::OtherKinds
                }
            }

            #[inline]
            fn hold<'state>(state: &State<'state>) -> Self::Held<'state> {
                ($($Argument::hold(state, $index),)*)
            }
        }
    };
}

function!(A 1);
function!(A 1, B 2);
function!(A 1, B 2, C 3);
function!(A 1, B 2, C 3, D 4);
function!(A 1, B 2, C 3, D 4, E 5);
function!(A 1, B 2, C 3, D 4, E 5, G 6);
function!(A 1, B 2, C 3, D 4, E 5, G 6, H 7);
function!(A 1, B 2, C 3, D 4, E 5, G 6, H 7, I 8);

#[inline]
fn return_or_raise<'call, R: Outcome>(
    state: State<'call>,
    function: impl FnOnce() -> R::During<'call>,
) -> Returned<'call> {
    // Unwind safe: `function` owns or borrows nothing that is used again after a panic.
    match catch_unwind(AssertUnwindSafe(|| R::into_result(function()))) {
        Ok(Ok(value)) => R::Value::give(value, state),
        Ok(Err(failure)) => state.raise_with_code(&failure.code, &failure.message),
        Err(panic) => raise_panic(&state, panic),
    }
}

#[cold]
fn raise_panic(state: &State<'_>, panic: Box<dyn Any + Send>) -> ! {
    let said = panic
        .downcast_ref::<&str>()
        .copied()
        .or(panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panicked");
    let message = format!("{}: {said}", state.function_name());
    drop_panic(panic);
    state.raise(&message)
}

/// What a panic of the value says is on stderr.
pub(crate) fn drop_quietly<T>(value: T) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(value))) {
        drop_panic(panic);
    }
}

/// What a function panics with can panic again when dropped. Then that is not dropped.
fn drop_panic(panic: Box<dyn Any + Send>) {
    if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(panic))) {
        mem::forget(again);
    }
}

impl Argument for f64 {
    type During<'call> = f64;
    type Held<'state> = f64;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_number(argument)
    }

    #[inline]
    fn hold(state: &State<'_>, argument: c_int) -> f64 {
        state.number(argument)
    }

    #[inline]
    fn lend(held: &mut f64) -> f64 {
        *held
    }
}

impl Argument for bool {
    type During<'call> = bool;
    type Held<'state> = bool;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_boolean(argument)
    }

    #[inline]
    fn hold(state: &State<'_>, argument: c_int) -> bool {
        state.boolean(argument)
    }

    #[inline]
    fn lend(held: &mut bool) -> bool {
        *held
    }
}

impl Argument for &str {
    type During<'call> = &'call str;
    type Held<'state> = &'state str;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_text(argument)
    }

    #[inline]
    fn hold<'state>(state: &State<'state>, argument: c_int) -> &'state str {
        str::from_utf8(state.text(argument))
            .unwrap_or_else(|_| state.refuse(argument, "UTF-8 text expected"))
    }

    #[inline]
    fn lend<'call>(held: &'call mut &str) -> &'call str {
        held
    }
}

impl Argument for &[u8] {
    type During<'call> = &'call [u8];
    type Held<'state> = &'state [u8];

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_text(argument)
    }

    #[inline]
    fn hold<'state>(state: &State<'state>, argument: c_int) -> &'state [u8] {
        state.text(argument)
    }

    #[inline]
    fn lend<'call>(held: &'call mut &[u8]) -> &'call [u8] {
        held
    }
}

impl Argument for Vec<&[u8]> {
    type During<'call> = Vec<&'call [u8]>;
    type Held<'state> = Vec<&'state [u8]>;

    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_table(argument)
    }

    fn hold<'state>(state: &State<'state>, argument: c_int) -> Vec<&'state [u8]> {
        state.texts(argument, |_, text| text)
    }

    #[inline]
    fn lend<'call>(held: &'call mut Vec<&[u8]>) -> Vec<&'call [u8]> {
        mem::take(held)
    }
}

impl Argument for Vec<&str> {
    type During<'call> = Vec<&'call str>;
    type Held<'state> = Vec<&'state str>;

    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_table(argument)
    }

    fn hold<'state>(state: &State<'state>, argument: c_int) -> Vec<&'state str> {
        /// Checking such a text again takes no longer than looking it up.
        const SHORT: usize = 256;

        // A table can name the same text at each place, and to check a long one so often would take hours.
        let mut known_texts: HashMap<_, &'state str> = HashMap::new();
        state.texts(argument, |place, text| {
            let check = || {
                str::from_utf8(text).unwrap_or_else(|_| {
                    state.refuse(argument, &format!("UTF-8 text expected at {place}"))
                })
            };
            if text.len() <= SHORT {
                check()
            } else {
                state.expect_memory(known_texts.try_reserve(1));
                known_texts.entry(text.as_ptr()).or_insert_with(check)
            }
        })
    }

    #[inline]
    fn lend<'call>(held: &'call mut Vec<&str>) -> Vec<&'call str> {
        mem::take(held)
    }
}

/// What a script can leave out.
impl<T: Argument> Argument for Option<T> {
    type During<'call> = Option<T::During<'call>>;
    type Held<'state> = Option<T::Held<'state>>;

    #[inline]
    fn fits(state: &State<'_>, argument: c_int) -> bool {
        state.is_missing(argument) || T::fits(state, argument)
    }

    #[inline]
    fn hold<'state>(state: &State<'state>, argument: c_int) -> Option<T::Held<'state>> {
        (!state.is_missing(argument)).then(|| T::hold(state, argument))
    }

    #[inline]
    fn lend<'call>(held: &'call mut Option<T::Held<'_>>) -> Option<T::During<'call>> {
        held.as_mut().map(T::lend)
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

/// `nil` in place of `None`.
impl<T: Value> Value for Option<T> {
    type During<'call> = Option<T::During<'call>>;
    const NEEDS_INTEGER_TYPES: bool = T::NEEDS_INTEGER_TYPES;

    #[inline]
    fn give<'call>(value: Self::During<'call>, state: State<'call>) -> Returned<'call> {
        match value {
            Some(value) => T::give(value, state),
            None => state.return_nil(),
        }
    }
}

/// The results of `A` and then those of `B`: `(f64, f64)` gives two, and `((f64, f64), f64)` three.
impl<A: Value, B: Value> Value for (A, B) {
    type During<'call> = (A::During<'call>, B::During<'call>);
    const NEEDS_INTEGER_TYPES: bool = A::NEEDS_INTEGER_TYPES || B::NEEDS_INTEGER_TYPES;

    #[inline]
    fn give<'call>((a, b): Self::During<'call>, state: State<'call>) -> Returned<'call> {
        let mut b = Pending(Some(b));
        state.return_both(
            |state| A::give(a, state),
            move |state| B::give(b.0.take().expect("only this takes it"), state),
        )
    }
}

/// A result that waits while another one is given. That can raise an error of Luau, which nothing may panic during.
struct Pending<T>(Option<T>);

impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        if mem::needs_drop::<T>() {
            drop_quietly(self.0.take());
        }
    }
}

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
                // Each `give` below first calls the one before it, so the results come in their order.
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
            type During<'call> = $Number;
            type Held<'state> = $Number;

            #[inline]
            fn fits(state: &State<'_>, argument: c_int) -> bool {
                state.is_number(argument)
            }

            #[inline]
            fn hold(state: &State<'_>, argument: c_int) -> $Number {
                let number = state.number(argument);
                let whole = number as $Number;
                if f64::from(whole) != number {
                    refuse_number(state, argument, $Number::MIN.into(), $Number::MAX.into())
                }
                whole
            }

            #[inline]
            fn lend(held: &mut $Number) -> $Number {
                *held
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
            type During<'call> = $Number;
            type Held<'state> = $Number;

            #[inline]
            fn fits(state: &State<'_>, argument: c_int) -> bool {
                state.is_number(argument) || state.integer_of($kind, argument).is_some()
            }

            #[inline]
            fn hold(state: &State<'_>, argument: c_int) -> $Number {
                let value = match state.integer_of($kind, argument) {
                    Some(integer) => integer.value(),
                    None => read_number_as($kind, state, argument),
                };
                // Both are in range.
                value as $Number
            }

            #[inline]
            fn lend(held: &mut $Number) -> $Number {
                *held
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
            type During<'call> = $Number;
            type Held<'state> = $Number;

            #[inline]
            fn fits(state: &State<'_>, argument: c_int) -> bool {
                state.is_number(argument)
            }

            #[inline]
            fn hold(state: &State<'_>, argument: c_int) -> $Number {
                let min = ($Number::MIN as i128).max(-LARGEST_EXACT);
                whole(state.number(argument))
                    .filter(|value| (min..=LARGEST_EXACT).contains(value))
                    .and_then(|value| value.try_into().ok())
                    .unwrap_or_else(|| refuse_number(state, argument, min, LARGEST_EXACT))
            }

            #[inline]
            fn lend(held: &mut $Number) -> $Number {
                *held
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
