//! What broke earlier versions of the bindgen, or could: one item for each case.

/// Hidden is hidden, but not what a public path leads to.
pub mod hidden {
    pub use self::brought::*;

    /// This one hides the `price` of `brought`. A script must not get it under that name.
    #[doc(hidden)]
    pub fn price() -> u32 {
        1
    }

    pub mod brought {
        pub fn price() -> u32 {
            2
        }
    }

    pub struct Till;

    #[doc(hidden)]
    impl Till {
        pub fn in_a_hidden_block() {}
    }

    impl Till {
        #[doc(hidden)]
        pub fn itself() {}
        pub fn open() {}
    }

    #[doc(hidden)]
    pub mod module {
        pub fn inside() {}
    }
    #[doc(hidden)]
    pub use self::brought::price as through_a_hidden_use;
    pub use self::module::inside as out_of_a_hidden_module;
    /// As in rustdoc, it is hidden under every name.
    pub use self::price as another_name_of_a_hidden_function;

    #[doc(hidden)]
    pub struct Type {
        pub field: f64,
    }
    impl Type {
        pub fn new() {}
    }
    /// An alias is an item of its own.
    pub type Shown = Type;
}

/// What is inside a type that only an alias leads to.
pub mod aliases {
    /// It has a name, but only `Byte` tells what `T` is in a call of `size`.
    pub struct Named<T>(T);
    impl<T> Named<T> {
        pub fn size() -> f64 {
            1.0
        }
    }
    pub type Byte = Named<u8>;
    /// These choose nothing.
    pub type Same<T> = Named<T>;
    pub type Old = New;
    pub struct New;
    impl New {
        pub fn new() -> f64 {
            1.0
        }
    }

    mod private {
        pub trait Leads {
            type To;
        }
        impl Leads for u8 {
            type To = Associated;
        }

        pub struct Clock;
        impl Clock {
            pub fn now() -> u64 {
                0
            }
        }

        pub struct Associated;
        impl Associated {
            pub fn count() -> u32 {
                0
            }
        }

        pub struct Data {
            pub shown: f64,
            #[doc(hidden)]
            pub hidden: f64,
            #[expect(dead_code)]
            private: f64,
        }

        pub enum Shape<T> {
            Circle(T),
            Square { side: T },
            Dot,
        }
        impl<T> Shape<T> {
            pub fn corners(_: T) -> u32 {
                0
            }
        }

        pub struct Of<T>(T);
        impl<T> Of<T> {
            pub fn take(_: T) {}
        }
        impl Of<u8> {
            pub fn of_a_byte() {}
        }
        impl Of<f64> {
            pub fn of_a_number() {}
        }
    }

    pub type Clock = private::Clock;
    pub type SameClock = private::Clock;
    pub type Data = private::Data;
    pub type Shape = private::Shape<f64>;
    pub type Associated = <u8 as private::Leads>::To;
    /// Of the two functions for one type, each alias has its own.
    pub type OfAByte = private::Of<u8>;
    pub type OfANumber = private::Of<f64>;
    pub type OfBytes = private::Of<Vec<u8>>;
    /// It has nothing of this crate.
    pub type Outcome<T> = Result<T, std::fmt::Error>;
}

/// Types that the crate has no name for.
pub mod nameless {
    pub trait Shape {
        fn area(&self) -> f64;
    }

    impl dyn Shape {
        pub fn unit() -> f64 {
            1.0
        }
    }
    impl dyn Shape + Send {
        pub fn unit_to_send() -> f64 {
            1.0
        }
    }

    /// An alias is a name for `dyn Trait`, but only for exactly this type.
    pub mod but_for_an_alias {
        mod private {
            pub trait Private {}
            impl dyn Private {
                pub fn of_a_private_trait() {}
            }
        }
        pub trait Named {}
        impl dyn Named {
            pub fn unit() {}
        }
        impl dyn Named + Send {
            pub fn unit_to_send() {}
        }
        pub type AnyNamed = dyn Named;
        pub type AnyPrivate = dyn private::Private;
    }
}

/// One path, several items.
pub mod same_path {
    /// A trait is no table, so the function keeps its name.
    #[expect(non_camel_case_types)]
    pub trait price {}
    pub fn price() -> f64 {
        0.0
    }

    /// Rust takes the variant, if it has a constructor.
    pub enum Shape {
        Circle(f64),
        Square { side: f64 },
    }
    #[expect(non_snake_case)]
    impl Shape {
        pub fn Circle(radius: f64) -> f64 {
            radius
        }
        pub fn Square() -> f64 {
            0.0
        }
    }

    /// Only one of the two is public. The other one is not in the way of a call from outside.
    pub struct Box<T>(T);
    impl Box<u8> {
        pub fn size() -> u32 {
            1
        }
    }
    impl Box<f64> {
        #[expect(dead_code)]
        fn size() -> u32 {
            8
        }
    }
}

/// A table is only under its best path, so the others are free.
pub mod free_paths {
    pub mod alpha {}
    pub use self::alpha as beta;
    pub fn beta() -> u32 {
        1
    }

    /// The function is in the table that there is, though `:` comes after `1` in the alphabet.
    pub struct A;
    pub use self::A as A1;
    impl A {
        pub fn inside() {}
    }
}

/// Bounds and generic code that rustc cannot follow to an end, or refuses only when it builds them.
pub mod built {
    use std::fmt::Display;

    pub trait Grows {
        type Next;
    }
    pub trait Endless {}
    pub struct Wrapped<T>(T);
    impl<T: Display> Display for Wrapped<T> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.fmt(f)
        }
    }
    impl Grows for f64 {
        type Next = Wrapped<f64>;
    }
    impl<T> Grows for Wrapped<T> {
        type Next = Wrapped<Wrapped<T>>;
    }
    impl<T: Grows<Next: Endless>> Endless for T {}
    impl Endless for &str {}

    /// rustc only gives up on `f64`.
    pub fn bound_without_end_for_numbers<T: Endless>(_: T) {}

    pub trait Leads {
        type To;
    }
    impl<T: Grows<Next: Leads>> Leads for T {
        type To = <T::Next as Leads>::To;
    }
    pub type AliasWithoutEnd = <f64 as Leads>::To;

    pub struct Pair<T, U>(T, U);
    impl<T: Leads> Pair<T, T::To> {
        pub fn count() -> u32 {
            2
        }
    }
    /// rustc already gives up when it is asked whether the `impl` with `count` is for this type.
    pub type PairOfNumbers = Pair<f64, u8>;

    /// Two versions of it cannot be in one program, because both have the label.
    #[allow(named_asm_labels)]
    pub fn one_label_for_all<T: Display>(value: T) -> String {
        unsafe { std::arch::asm!("one_label_for_all: nop") };
        value.to_string()
    }

    /// The same with two functions. They are so long that rustc would give each a codegen unit of its own.
    macro_rules! long_with_a_label {
        ($module:ident) => {
            pub mod $module {
                #[allow(named_asm_labels)]
                pub fn long<T: std::fmt::Display>(value: T) -> String {
                    unsafe { std::arch::asm!("one_label_for_two: nop") };
                    let mut text = String::new();
                    six_times!(six_times!(six_times!(six_times!(text.push_str(&value.to_string())))));
                    text
                }
            }
        };
    }
    macro_rules! six_times {
        ($line:expr) => {{ $line; $line; $line; $line; $line; $line; }};
    }
    long_with_a_label!(one);
    long_with_a_label!(other);

    pub fn type_without_end<T: Display>(value: T) -> usize {
        fn wrap<T: Display>(value: T, times: usize) -> usize {
            if times == 0 {
                return value.to_string().len();
            }
            wrap(Wrapped(value), times - 1)
        }
        wrap(value, 3)
    }

    pub trait Known {
        const IS_NUMBER: bool;
    }
    impl Known for f64 {
        const IS_NUMBER: bool = true;
    }
    impl Known for &str {
        const IS_NUMBER: bool = false;
    }

    pub fn fails_directly<T: Known>(_: T) {
        const { assert!(T::IS_NUMBER) }
    }

    pub fn fails_with_two_lines<T: ToString>(_: T) {
        const { assert!(size_of::<T>() == 1, "the first line,\nand the second") }
    }

    pub fn fails_deep_inside<T: Known>(value: T) {
        fn inner<T: Known>(_: T) {
            const { assert!(!T::IS_NUMBER) }
        }
        inner(value);
    }
}

/// Values that `luau-vm` does not take from the function itself, but from a closure around the call.
pub mod results {
    pub fn text_for_ever(_: f64) -> &'static str {
        ""
    }

    pub fn text_for_ever_or_error(_: &str) -> Result<&'static str, std::fmt::Error> {
        Ok("")
    }

    pub fn text_of_the_argument_or_error(text: &str) -> Result<&str, std::str::Utf8Error> {
        Ok(text)
    }

    pub fn never() -> ! {
        panic!()
    }

    /// Its lifetime is a parameter of the function, and not of the type `fn(..)`.
    pub fn named_lifetime<'a: 'a>(text: &'a str) -> &'a str {
        text
    }

    #[derive(Debug)]
    pub struct Borrows<'a>(&'a str);

    impl std::fmt::Display for Borrows<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }
    impl std::error::Error for Borrows<'_> {}

    pub fn error_that_borrows(text: &str) -> Result<(), Borrows<'_>> {
        Err(Borrows(text))
    }

    /// The message is what the trait gives, and not this method.
    #[derive(Debug)]
    pub struct SaysAnotherThing;

    impl SaysAnotherThing {
        #[expect(clippy::inherent_to_string_shadow_display)]
        pub fn to_string(&self) -> u32 {
            0
        }
        pub fn kind(&self) -> &'static str {
            "Another"
        }
    }
    impl std::fmt::Display for SaysAnotherThing {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a thing")
        }
    }
    impl std::error::Error for SaysAnotherThing {}

    pub fn error_with_a_method_to_string() -> Result<(), SaysAnotherThing> {
        Err(SaysAnotherThing)
    }
}

/// Reasons that could be mistaken for something else.
pub mod reasons {
    use std::fmt::Display;

    pub struct String;

    pub fn own_string(_: String) {}

    pub fn string_of_rust(_: std::string::String) {}

    type Twice<T> = (T, T);
    type Many<T> = Twice<Twice<Twice<Twice<Twice<Twice<T>>>>>>;

    /// Its name would fill a book.
    pub fn type_that_doubles(_: Many<Many<f64>>) {}

    pub fn neither_number_nor_text<T: Into<u32>>(_: T) {}

    /// Trying each choice for all of them would take more than a million calls.
    #[rustfmt::skip]
    pub fn many_choices(
        _: impl Display, _: impl Display, _: impl Display, _: impl Display, _: impl Display,
        _: impl Display, _: impl Display, _: impl Display, _: impl Display, _: impl Display,
        _: impl Display, _: impl Display, _: impl Display, _: impl Display, _: impl Display,
        _: impl Display, _: impl Display, _: impl Display, _: impl Display, _: impl Display,
    ) {
    }
}

#[doc(hidden)]
pub extern crate alloc as hidden_crate;
/// The compiled crate has no difference between the two.
pub extern crate core as shown_crate;

/// It is the same with blocks. Nothing links this sample, so there need not be such functions.
#[expect(unused_doc_comments)]
#[doc(hidden)]
unsafe extern "C" {
    pub safe fn hidden_in_a_block(of: f64) -> f64;
}
unsafe extern "C" {
    pub safe fn shown_in_a_block(of: f64) -> f64;
    pub fn unsafe_in_a_block(of: f64) -> f64;
    #[doc(hidden)]
    pub safe fn hidden_itself(of: f64) -> f64;
}

/// Rust takes the variant for `Answer::Ready`, also where the function would fit.
#[allow(non_snake_case)]
pub mod hidden_by_a_variant {
    use std::io::Error;

    pub enum Answer {
        Ready(u32),
    }

    impl Answer {
        pub fn Ready(of: u32) -> Result<u32, Error> {
            Ok(of + 1)
        }

        pub fn map_err<T, F: FnOnce(Error) -> T>(self, _: F) -> Result<u32, T> {
            let Answer::Ready(of) = self;
            Ok(of)
        }
    }
}
