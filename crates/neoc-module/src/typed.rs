//! What lets [`Module::function`](crate::Module::function) take an ordinary Rust function.

use std::{
    any::{Any, TypeId, type_name},
    ffi::c_void,
    fmt::Display,
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    ptr::{self, NonNull},
};

use crate::{
    data::{Data, KeptData, text_as_data},
    interface::{DEEPEST_DATA, List, NamedData, Payload, Returned, Text, kind},
};

/// An error with a code, so that scripts need not match its text to know what failed.
///
/// A script gets a table with `code` and `message`, and `tostring` puts the place in the script before the message.
pub trait ErrorCode: Display {
    fn code(&self) -> &str;
}

/// A function that takes these `Arguments`, a tuple, and returns an `R`, in a call as long as `'call`.
#[diagnostic::on_unimplemented(
    message = "scripts cannot call `{Self}` as it is",
    note = "it can take up to 8 arguments: `f64`, `bool`, `&str`, `&[u8]`, `neoc_module::Data`, whole numbers of up to 64 \
            bits, and of a type of your own `&T`, `&mut T` or `neoc_module::Object<T>`",
    note = "it can return `()`, `f64`, `bool`, `String`, `Vec<u8>`, a `&str` or `&[u8]` from its arguments, whole numbers of \
            up to 64 bits, a `Vec` of `String` or `Vec<u8>`, `neoc_module::Data`, an `Option` of `f64`, `bool`, a text or that, \
            an `Object`, or a `Result` of one of these and an error with a \
            `neoc_module::ErrorCode`",
    note = "a closure must name the types of its arguments, and cannot return a borrowed text: only a `fn` can"
)]
pub trait Function<'call, Arguments, R>: Sized {
    #[doc(hidden)]
    const PARAMETERS: &'static [TypeOf];
    #[doc(hidden)]
    const RESULT: TypeOf;

    /// What `neoc` calls: a [`Call`](crate::interface::Call).
    ///
    /// # Safety
    /// As that says, and [`forget`] must have been called with the function.
    #[doc(hidden)]
    unsafe extern "C" fn call(arguments: *const Payload, result: *mut Returned);
}

/// What stands for a type until the library is complete, and says where the [`ObjectType`](crate::interface::ObjectType) is.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum TypeOf {
    Plain(u32),
    /// The kind, the type, and its name for an error.
    Object(u32, TypeId, fn() -> &'static str),
}

/// A value of a type of your own that a script holds. A function returns one to give it away, and takes one to have it for
/// itself, after which the script's is gone. To only use what a script holds, a function takes a `&T` or `&mut T`.
///
/// The type needs a name for scripts: see [`Module::object`](crate::Module::object). It must own all that it has, because a
/// script can keep it. A script moves with it to other threads, but only one uses it at a time.
///
/// Luau's collector drops a value some time after no script can reach it. It does not see how much memory the values have.
pub struct Object<T>(Box<T>);

impl<T> Object<T> {
    pub fn new(value: T) -> Self {
        Self(Box::new(value))
    }

    pub fn into_inner(self) -> T {
        *self.0
    }
}

/// The destructor of every `T`, for [`ObjectType`](crate::interface::ObjectType).
///
/// # Safety
/// The pointer must come from an `Object<T>` that was given away, and nobody may use it after this.
pub unsafe extern "C" fn drop_object<T>(object: *mut c_void) {
    // SAFETY: as above.
    let object = unsafe { Box::from_raw(object.cast::<T>()) };
    // Nobody is there who could get the panic. What it says is on stderr.
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(object))) {
        message_of_panic(panic);
    }
}

macro_rules! object {
    ($($Type:ty, $During:ty, $KIND:ident, $read:expr;)*) => {$(
        impl<T: Send + 'static> Sealed for $Type {}

        impl<T: Send + 'static> Argument for $Type {
            type During<'call> = $During;
            const TYPE: TypeOf = TypeOf::Object(kind::$KIND, TypeId::of::<T>(), type_name::<T>);

            unsafe fn read<'call>(payload: &Payload) -> Self::During<'call> {
                // SAFETY: as above. The object comes from an `Object` with this type, and the kind says how it can be used.
                unsafe { $read(payload.object.cast::<T>()) }
            }
        }
    )*};
}

object! {
    &T, &'call T, OBJECT_TO_READ, |object: *mut T| &*object;
    &mut T, &'call mut T, OBJECT_TO_CHANGE, |object: *mut T| &mut *object;
    Object<T>, Object<T>, OBJECT, |object| Object(Box::from_raw(object));
}

impl<T: Send + 'static> Value for Object<T> {
    type During<'call> = Self;
    const TYPE: TypeOf = <Self as Argument>::TYPE;

    fn give(value: Self::During<'_>) -> Returned {
        let object = Box::into_raw(value.0).cast();
        plain(kind::OBJECT, Payload { object })
    }
}

/// Keeps others from implementing the traits below. `neoc` follows the pointers in what these return.
pub trait Sealed {}

/// A type that a function can take.
pub trait Argument: Sealed {
    /// The same type, borrowed for one call.
    type During<'call>;

    #[doc(hidden)]
    const TYPE: TypeOf;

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
    const TYPE: TypeOf;

    #[doc(hidden)]
    fn give(value: Self::During<'_>) -> Returned;
}

/// What a function returns: a [`Value`], or a `Result` with one.
pub trait Outcome: Sealed {
    type During<'call>;

    #[doc(hidden)]
    const TYPE: TypeOf;

    #[doc(hidden)]
    fn give(outcome: Self::During<'_>) -> Returned;
}

/// Keeps a function that captures nothing, so that [`forgotten`] finds it. For `neoc` too.
#[doc(hidden)]
pub fn forget<F>(function: F) {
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
/// [`forget`] must have been called with an `F`, so it has no size.
#[doc(hidden)]
#[inline]
pub unsafe fn forgotten<F>() -> &'static F {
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
    const PARAMETERS: &'static [TypeOf] = &[];
    const RESULT: TypeOf = R::TYPE;

    unsafe extern "C" fn call(_: *const Payload, result: *mut Returned) {
        // SAFETY: as above. `neoc` has room for the result.
        unsafe { result.write(catch_panic(|| R::give(forgotten::<F>()()))) };
    }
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
            const PARAMETERS: &'static [TypeOf] = &[$($Argument::TYPE),*];
            const RESULT: TypeOf = R::TYPE;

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

/// Functions of one argument, of two, and so on: those in the brackets, and one more each time.
macro_rules! functions {
    ([$($Argument:ident $index:literal)*]) => {};
    ([$($Argument:ident $index:literal)*] $Next:ident $next:literal $($rest:tt)*) => {
        function!($($Argument $index)* $Next $next);
        functions!([$($Argument $index)* $Next $next] $($rest)*);
    };
}

functions!([] A 0 B 1 C 2 D 3 E 4 G 5 H 6 I 7);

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
        // Only texts, plain data and lists of both are in it. Dropping those does not panic.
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

impl Sealed for Data {}

impl Argument for Data {
    type During<'call> = Self;
    const TYPE: TypeOf = TypeOf::Plain(kind::DATA);

    unsafe fn read<'call>(payload: &Payload) -> Self::During<'call> {
        // SAFETY: as above.
        unsafe { Self::from_interface(&*payload.data) }
    }
}

impl Value for Data {
    type During<'call> = Self;
    const TYPE: TypeOf = TypeOf::Plain(kind::DATA);

    fn give(value: Self) -> Returned {
        let mut kept = KeptData::default();
        let Some(data) = value.to_interface(&mut kept, 0) else {
            value.drop_flat();
            let message =
                format!("the native module made more than {DEEPEST_DATA} tables in each other");
            return give_text(kind::PANIC, message);
        };
        let data = kept.pointer_to(data);
        // Moving a text, a list or a map does not move what it has.
        owned(kind::DATA, (value, kept), |_| Payload { data })
    }
}

impl<T: Sealed> Sealed for Option<T> {}

impl<T: Value> Value for Option<T>
where
    for<'call> T::During<'call>: Into<Data>,
{
    type During<'call> = Option<T::During<'call>>;
    const TYPE: TypeOf = TypeOf::Plain(kind::DATA);

    fn give(value: Self::During<'_>) -> Returned {
        <Data as Value>::give(value.into())
    }
}

impl Argument for &str {
    type During<'call> = &'call str;
    const TYPE: TypeOf = TypeOf::Plain(kind::TEXT);

    unsafe fn read<'call>(payload: &Payload) -> &'call str {
        // SAFETY: as above, and a text is UTF-8.
        unsafe { str::from_utf8_unchecked(payload.text.items()) }
    }
}

impl Argument for &[u8] {
    type During<'call> = &'call [u8];
    const TYPE: TypeOf = TypeOf::Plain(kind::BYTES);

    unsafe fn read<'call>(payload: &Payload) -> &'call [u8] {
        // SAFETY: as above.
        unsafe { payload.text.items() }
    }
}

macro_rules! borrowed_text {
    ($($Text:ty, $KIND:ident);*) => {$(
        impl Sealed for &$Text {}

        impl Value for &$Text {
            type During<'call> = &'call $Text;
            const TYPE: TypeOf = TypeOf::Plain(kind::$KIND);

            fn give(value: Self::During<'_>) -> Returned {
                // It comes from an argument, which is there as long as the result, or is there forever.
                let text = List::new(value.as_ref());
                plain(kind::$KIND, Payload { text })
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
            const TYPE: TypeOf = TypeOf::Plain(kind::$KIND);

            fn give(value: Self::During<'_>) -> Returned {
                give_text(kind::$KIND, value)
            }
        }

        impl Sealed for Vec<$Text> {}

        impl Value for Vec<$Text> {
            type During<'call> = Self;
            const TYPE: TypeOf = TypeOf::Plain(kind::$KIND_OF_LIST);

            fn give(values: Self::During<'_>) -> Returned {
                give_texts(kind::$KIND_OF_LIST, values)
            }
        }
    )*};
}

owned_text!(String, TEXT, LIST_OF_TEXT; Vec<u8>, BYTES, LIST_OF_BYTES);

impl Sealed for bool {}

impl Argument for bool {
    type During<'call> = Self;
    const TYPE: TypeOf = TypeOf::Plain(kind::BOOL);

    unsafe fn read<'call>(payload: &Payload) -> Self::During<'call> {
        // SAFETY: as above.
        unsafe { payload.unsigned != 0 }
    }
}

impl Value for bool {
    type During<'call> = Self;
    const TYPE: TypeOf = TypeOf::Plain(kind::BOOL);

    fn give(value: Self::During<'_>) -> Returned {
        let unsigned = value.into();
        plain(kind::BOOL, Payload { unsigned })
    }
}

impl Sealed for () {}

impl Value for () {
    type During<'call> = ();
    const TYPE: TypeOf = TypeOf::Plain(kind::NOTHING);

    fn give((): Self::During<'_>) -> Returned {
        plain(kind::NOTHING, Payload { unsigned: 0 })
    }
}

macro_rules! number {
    ($($Number:ident $KIND:ident $field:ident),*) => {$(
        impl Sealed for $Number {}

        impl Argument for $Number {
            type During<'call> = Self;
            const TYPE: TypeOf = TypeOf::Plain(kind::$KIND);

            unsafe fn read<'call>(payload: &Payload) -> Self::During<'call> {
                // SAFETY: as above. `neoc` has checked that it is in range.
                unsafe { payload.$field as Self::During<'call> }
            }
        }

        impl Value for $Number {
            type During<'call> = Self;
            const TYPE: TypeOf = TypeOf::Plain(kind::$KIND);

            fn give(value: Self::During<'_>) -> Returned {
                plain(kind::$KIND, Payload { $field: value as _ })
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
    const TYPE: TypeOf = <T as Value>::TYPE;

    fn give(value: T::During<'_>) -> Returned {
        T::give(value)
    }
}

impl<T: Value, E: ErrorCode> Sealed for Result<T, E> {}

impl<T: Value, E: ErrorCode> Outcome for Result<T, E> {
    type During<'call> = Result<T::During<'call>, E>;
    const TYPE: TypeOf = T::TYPE;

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
