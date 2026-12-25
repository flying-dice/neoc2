//! What lets [`Module::function`](crate::Module::function) take an ordinary Rust function.

use std::{
    any::Any,
    ffi::c_void,
    fmt::Display,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::{self, NonNull},
};

use crate::interface::{List, Payload, Returned, Text, kind};

/// An error with a code, so that scripts need not match its text to know what failed.
///
/// A script gets a table with `code` and `message`, and `tostring` puts the place in the script before the message.
pub trait ErrorCode: Display {
    fn code(&self) -> &str;
}

/// A function that takes these `Arguments`, a tuple, and returns an `R`, in a call as long as `'call`.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as it is",
    note = "it can take up to 8 arguments: `f64`, `&str`, and whole numbers of up to 64 bits",
    note = "it can return `()`, `f64`, `String`, a `&str` from its arguments, whole numbers of up to 64 bits, or a \
            `Result` of one of these and an error with a `neoc_module::ErrorCode`",
    note = "a closure must name the types of its arguments, and cannot return a `&str`: only a `fn` can"
)]
pub trait Function<'call, Arguments, R>: Sized {
    #[doc(hidden)]
    const PARAMETERS: &'static [u32];
    #[doc(hidden)]
    const RESULT: u32;

    /// What `neoc` calls: a [`Call`](crate::interface::Call).
    ///
    /// # Safety
    /// As that says, and [`forget`] must have been called with the function.
    #[doc(hidden)]
    unsafe extern "C" fn call(arguments: *const Payload, result: *mut Returned);
}

/// Keeps others from implementing the traits below. `neoc` follows the pointers in what these return.
pub trait Sealed {}

/// A type that a function can take.
pub trait Argument: Sealed {
    /// The same type, borrowed for one call.
    type During<'call>;

    #[doc(hidden)]
    const KIND: u32;

    /// # Safety
    /// The payload must be of this kind, and what it points to must be there for `'call`.
    #[doc(hidden)]
    unsafe fn read<'call>(payload: &Payload) -> Self::During<'call>;
}

/// A type that a function can return, or that can be in the `Ok` of its `Result`.
pub trait Value: Sealed {
    /// The same type, borrowed from the arguments of one call.
    type During<'call>;

    #[doc(hidden)]
    const KIND: u32;

    #[doc(hidden)]
    fn give(value: Self::During<'_>) -> Returned;
}

/// What a function returns: a [`Value`], or a `Result` with one.
pub trait Outcome: Sealed {
    type During<'call>;

    #[doc(hidden)]
    const KIND: u32;

    #[doc(hidden)]
    fn give(outcome: Self::During<'_>) -> Returned;
}

/// Keeps a function that captures nothing, so that [`forgotten`] finds it.
pub fn forget<F>(function: F) {
    const {
        assert!(
            size_of::<F>() == 0,
            "a function of a module cannot capture anything"
        );
        assert!(
            !mem::needs_drop::<F>(),
            "what a function captures would never be dropped"
        );
    };
    mem::forget(function);
}

/// # Safety
/// [`forget`] must have been called with an `F`, so it has no size.
unsafe fn forgotten<F>() -> &'static F {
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

    unsafe extern "C" fn call(_: *const Payload, result: *mut Returned) {
        // SAFETY: as above. `neoc` has room for the result.
        unsafe { result.write(catch_panic(|| R::give(forgotten::<F>()()))) };
    }
}

macro_rules! function {
    ($($Argument:ident $index:literal),*) => {
        impl<'call, F, R, $($Argument),*> Function<'call, ($($Argument,)*), R> for F
        where
            // The first tells the types from the function, the second is what is called.
            F: Fn($($Argument),*) -> R + Fn($($Argument::During<'call>),*) -> R::During<'call> + 'static,
            $($Argument: Argument,)*
            R: Outcome,
        {
            const PARAMETERS: &'static [u32] = &[$($Argument::KIND),*];
            const RESULT: u32 = R::KIND;

            #[allow(non_snake_case)]
            unsafe extern "C" fn call(arguments: *const Payload, result: *mut Returned) {
                // SAFETY: as above. `neoc` passes arguments of these kinds, which stay until this returns, and has room for
                // the result.
                unsafe {
                    $(let $Argument = $Argument::read(&*arguments.add($index));)*
                    result.write(catch_panic(|| R::give(forgotten::<F>()($($Argument),*))));
                }
            }
        }
    };
}

function!(A 0);
function!(A 0, B 1);
function!(A 0, B 1, C 2);
function!(A 0, B 1, C 2, D 3);
function!(A 0, B 1, C 2, D 3, E 4);
function!(A 0, B 1, C 2, D 3, E 4, G 5);
function!(A 0, B 1, C 2, D 3, E 4, G 5, H 6);
function!(A 0, B 1, C 2, D 3, E 4, G 5, H 6, I 7);

fn catch_panic(run: impl FnOnce() -> Returned) -> Returned {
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
    // What a function panics with can panic again when dropped. Then that is not dropped.
    if let Err(again) = catch_unwind(AssertUnwindSafe(|| drop(panic))) {
        mem::forget(again);
    }
    message
}

/// A payload that needs no memory of its own.
fn plain(kind: u32, payload: Payload) -> Returned {
    Returned {
        kind,
        payload,
        free: None,
        owner: ptr::null_mut(),
    }
}

/// A payload that points to what `owner` has on the heap, once that is there to stay: before, moving the owner could make a
/// pointer into it invalid.
fn owned<T>(kind: u32, owner: T, payload: impl FnOnce(&T) -> Payload) -> Returned {
    unsafe extern "C" fn free<T>(owner: *mut c_void) {
        // SAFETY: `neoc` calls this once, with the pointer made below, and no longer uses the payload.
        let owner = unsafe { Box::from_raw(owner.cast::<T>()) };
        // Only texts are in it, which do not panic.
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

fn text(text: &str) -> Text {
    List::new(text.as_bytes())
}

fn give_text(kind: u32, value: String) -> Returned {
    owned(kind, value, |value| Payload { text: text(value) })
}

impl Sealed for &str {}

impl Argument for &str {
    type During<'call> = &'call str;
    const KIND: u32 = kind::TEXT;

    unsafe fn read<'call>(payload: &Payload) -> &'call str {
        // SAFETY: as above, and a text is UTF-8.
        unsafe { str::from_utf8_unchecked(payload.text.items()) }
    }
}

impl Value for &str {
    type During<'call> = &'call str;
    const KIND: u32 = kind::TEXT;

    fn give(value: Self::During<'_>) -> Returned {
        // It comes from an argument or is there forever, so it outlives the call.
        plain(<Self as Value>::KIND, Payload { text: text(value) })
    }
}

impl Sealed for String {}

impl Value for String {
    type During<'call> = Self;
    const KIND: u32 = kind::TEXT;

    fn give(value: Self::During<'_>) -> Returned {
        give_text(<Self as Value>::KIND, value)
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
    ($($Number:ident $KIND:ident $field:ident),*) => {$(
        impl Sealed for $Number {}

        impl Argument for $Number {
            type During<'call> = Self;
            const KIND: u32 = kind::$KIND;

            unsafe fn read<'call>(payload: &Payload) -> Self::During<'call> {
                // SAFETY: as above. `neoc` has checked that it is in range.
                unsafe { payload.$field as Self::During<'call> }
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

number!(
    f64 F64 number,
    u8 U8 unsigned, u16 U16 unsigned, u32 U32 unsigned, u64 U64 unsigned, usize USIZE unsigned,
    i8 I8 signed, i16 I16 signed, i32 I32 signed, i64 I64 signed, isize ISIZE signed
);

impl<T: Value> Outcome for T {
    type During<'call> = T::During<'call>;
    const KIND: u32 = <T as Value>::KIND;

    fn give(value: T::During<'_>) -> Returned {
        T::give(value)
    }
}

impl<T: Value, E: ErrorCode> Sealed for Result<T, E> {}

impl<T: Value, E: ErrorCode> Outcome for Result<T, E> {
    type During<'call> = Result<T::During<'call>, E>;
    const KIND: u32 = T::KIND;

    fn give(result: Result<T::During<'_>, E>) -> Returned {
        let error = match result {
            Ok(value) => return T::give(value),
            Err(error) => error,
        };
        give_error(error.code(), &error.to_string())
    }
}

fn give_error(code: &str, message: &str) -> Returned {
    struct Texts {
        /// Point into `joined`.
        lists: [Text; 2],
        _joined: String,
    }

    let joined = format!("{code}{message}");
    let (code, message) = joined.split_at(code.len());
    // Moving a `String` does not move its text.
    let lists = [text(code), text(message)];
    let texts = Texts {
        lists,
        _joined: joined,
    };
    owned(kind::ERROR, texts, |texts| Payload {
        texts: List::new(&texts.lists),
    })
}
