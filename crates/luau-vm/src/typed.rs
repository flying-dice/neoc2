//! What lets [`Vm::offer`](crate::Vm::offer) take an ordinary Rust function.
//!
//! All of it is safe code on top of [`State`]. A Luau error must not reach `catch_unwind`, which
//! would end the process, so only the function itself runs in there, and what it returns is made
//! ready there. Reading arguments, returning and raising, which can all raise, happen outside.

use std::{
    any::Any,
    ffi::c_int,
    fmt::Display,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    str,
};

use crate::state::{Returned, State};

/// An error with a code, so that scripts need not match its text to know what failed.
///
/// A script gets a table with `code` and `message`, and `tostring` puts the place in the script
/// before the message.
pub trait ErrorCode: Display {
    fn code(&self) -> &str;
}

/// A function that takes these `Arguments`, a tuple, and returns an `R`.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as it is",
    note = "it can take up to 8 arguments: `f64`, `&str`, and whole numbers of up to 32 bits",
    note = "whole numbers of 64 bits, `usize` too, would lose digits: Luau's numbers are `f64`",
    note = "a closure must name the types of its arguments"
)]
pub trait Function<Arguments, R> {
    fn call<'call>(&self, state: State<'call>) -> Returned<'call>
    where
        R: Outcome;
}

/// A type that a function can take.
pub trait Argument {
    /// The same type, with the lifetime of one call. A function that wants to keep what it borrows
    /// for longer does not compile.
    type During<'call>;

    /// Raises an error in the script if it passed something else.
    fn read<'call>(state: &State<'call>, argument: c_int) -> Self::During<'call>;
}

/// A type that a function can return, or that can be in the `Ok` of its `Result`.
///
/// Dropping it must not panic, because that happens outside `catch_unwind`.
#[diagnostic::on_unimplemented(
    message = "a function cannot give a `{Self}` to scripts",
    note = "it can give `()`, `f64`, `String`, whole numbers of up to 32 bits, or a `Result` of \
            one of these and an error that implements `luau_vm::ErrorCode`",
    note = "whole numbers of 64 bits, `usize` too, would lose digits: Luau's numbers are `f64`"
)]
pub trait Value {
    fn give(self, state: State<'_>) -> Returned<'_>;
}

/// What a function returns: a [`Value`], or a `Result` with one.
pub trait Outcome {
    type Value: Value;

    /// Runs where a panic is caught, and leaves nothing behind whose destructor could panic.
    fn into_result(self) -> Result<Self::Value, Failure>;
}

/// What is left of an error when only its texts are needed.
pub struct Failure {
    code: String,
    message: String,
}

macro_rules! function {
    ($($Argument:ident $index:literal),*) => {
        impl<F, R, $($Argument),*> Function<($($Argument,)*), R> for F
        where
            // The first tells the types from the function, the second that any call's lifetime will do.
            F: Fn($($Argument),*) -> R + for<'call> Fn($($Argument::During<'call>),*) -> R,
            $($Argument: Argument,)*
        {
            #[inline]
            #[allow(non_snake_case)]
            fn call<'call>(&self, state: State<'call>) -> Returned<'call>
            where
                R: Outcome,
            {
                $(let $Argument = $Argument::read(&state, $index);)*
                // Says which of the two `Fn` is meant.
                fn as_fn<$($Argument,)* R>(function: impl Fn($($Argument),*) -> R) -> impl Fn($($Argument),*) -> R {
                    function
                }
                return_or_raise(state, move || as_fn(self)($($Argument),*))
            }
        }
    };
}

function!();
function!(A 1);
function!(A 1, B 2);
function!(A 1, B 2, C 3);
function!(A 1, B 2, C 3, D 4);
function!(A 1, B 2, C 3, D 4, E 5);
function!(A 1, B 2, C 3, D 4, E 5, G 6);
function!(A 1, B 2, C 3, D 4, E 5, G 6, H 7);
function!(A 1, B 2, C 3, D 4, E 5, G 6, H 7, I 8);

#[inline]
fn return_or_raise<R: Outcome>(state: State<'_>, function: impl FnOnce() -> R) -> Returned<'_> {
    // Unwind safe: `function` owns or borrows nothing that is used again after a panic.
    match catch_unwind(AssertUnwindSafe(|| function().into_result())) {
        Ok(Ok(value)) => value.give(state),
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
    // What a function panics with can panic again when dropped. Then that is not dropped.
    if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(panic))) {
        mem::forget(again);
    }
    state.raise(&message)
}

impl Argument for f64 {
    type During<'call> = f64;

    #[inline]
    fn read(state: &State<'_>, argument: c_int) -> f64 {
        state.number(argument)
    }
}

impl Argument for &str {
    type During<'call> = &'call str;

    #[inline]
    fn read<'call>(state: &State<'call>, argument: c_int) -> &'call str {
        str::from_utf8(state.text(argument))
            .unwrap_or_else(|_| state.refuse(argument, "UTF-8 text expected"))
    }
}

impl Value for f64 {
    #[inline]
    fn give(self, state: State<'_>) -> Returned<'_> {
        state.return_number(self)
    }
}

impl Value for String {
    #[inline]
    fn give(self, state: State<'_>) -> Returned<'_> {
        state.return_text(&self)
    }
}

impl Value for () {
    #[inline]
    fn give(self, state: State<'_>) -> Returned<'_> {
        state.return_nothing()
    }
}

#[cold]
fn refuse_number(state: &State<'_>, argument: c_int, min: f64, max: f64) -> ! {
    let expected = format!("whole number from {min} to {max} expected");
    state.refuse(argument, &expected)
}

/// Whole numbers that `f64` holds exactly.
macro_rules! whole_number {
    ($($Number:ident)*) => {$(
        impl Argument for $Number {
            type During<'call> = $Number;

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

        impl Value for $Number {
            #[inline]
            fn give(self, state: State<'_>) -> Returned<'_> {
                state.return_number(self.into())
            }
        }
    )*};
}

whole_number!(i8 i16 i32 u8 u16 u32);

impl<T: Value> Outcome for T {
    type Value = T;

    #[inline]
    fn into_result(self) -> Result<T, Failure> {
        Ok(self)
    }
}

impl<T: Value, E: ErrorCode> Outcome for Result<T, E> {
    type Value = T;

    #[inline]
    fn into_result(self) -> Result<T, Failure> {
        self.map_err(|error| Failure {
            code: error.code().to_owned(),
            message: error.to_string(),
        })
    }
}
