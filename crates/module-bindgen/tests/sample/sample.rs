//! One public item of each case that the rules tell apart, or rustc for them.
#![feature(cfg_version, doc_cfg, insides, never_type)]

pub use base::{insides, primitive, stability, text};
/// The file that explains this one is not given to the bindgen.
pub use std::mem::swap;

macro_rules! implement_error {
    ($Type:ty) => {
        impl std::fmt::Display for $Type {
            fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                Ok(())
            }
        }
        impl std::error::Error for $Type {}
    };
}

/// As many `Box` as there are signs.
macro_rules! nested {
    (- $($more:tt)*) => { Box<nested!($($more)*)> };
    () => { u8 };
}

pub mod offered {
    /// Names that Rust or Luau only takes with something around them.
    pub mod names {
        pub fn end() {}
        pub fn grüße() {}
        pub fn r#loop() {}
        pub mod r#type {
            pub fn plain() {}
        }
    }

    pub fn numbers(whole: u8, exact: u64, position: usize, any: f64) -> i64 {
        i64::from(whole) + exact as i64 + position as i64 + any as i64
    }

    pub fn borrows<'a>(text: &'a str, _: &str) -> &'a str {
        text
    }

    pub fn text_for_ever() -> &'static str {
        ""
    }

    pub fn text_through_an_alias(text: Lent<'_>) -> String {
        text.to_owned()
    }

    pub type Lent<'a> = &'a str;

    pub fn nothing() {}

    pub fn ends() -> ! {
        panic!()
    }

    pub extern "C" fn like_c(number: i32) -> i32 {
        number
    }

    /// Offered for its function.
    pub struct WithFunction;

    impl WithFunction {
        pub fn count() -> u32 {
            0
        }

        pub fn method(&self) {}
    }

    pub enum EnumWithFunction {}

    impl EnumWithFunction {
        pub fn count() -> u32 {
            0
        }
    }

    pub union UnionWithFunction {
        pub whole: u32,
    }

    impl UnionWithFunction {
        pub fn count() -> u32 {
            0
        }
    }

    /// A value has the field, and the type has the function.
    pub struct WithField {
        pub count: u32,
    }

    impl WithField {
        pub fn count() -> u32 {
            0
        }
    }

    /// Only one type has the function, so Rust knows which one is meant.
    pub struct Fixed<T>(T);

    impl Fixed<u8> {
        pub fn count() -> u32 {
            0
        }
    }
}

/// What a script gets when a function fails.
pub mod errors {
    pub type Outcome<T = u32, E = HTTPParseError> = Result<T, E>;

    pub fn name_of_the_type(_: &str) -> Result<u32, HTTPParseError> {
        Err(HTTPParseError)
    }

    pub fn only_fails() -> Result<!, HTTPParseError> {
        Err(HTTPParseError)
    }

    pub fn default_of_an_alias() -> Outcome {
        Ok(0)
    }

    pub fn borrowed() -> Result<(), &'static HTTPParseError> {
        Err(&HTTPParseError)
    }

    pub fn kind_of_another_crate() -> base::Outcome<()> {
        Err(base::Failure)
    }

    pub fn kind_of_an_undescribed_type() -> Result<(), std::io::Error> {
        Ok(())
    }

    pub fn kind_as_text() -> Result<(), KindAsText> {
        Err(KindAsText)
    }

    pub fn kind_that_changes_it() -> Result<(), KindThatChanges> {
        Err(KindThatChanges)
    }

    pub fn never() -> Result<u32, !> {
        Ok(0)
    }

    /// Only the call of a script shows that this prints a sentence, and that the next three print no
    /// name either.
    pub fn kind_with_words_of_its_own() -> Result<(), KindWithWords> {
        Err(KindWithWords)
    }

    pub fn kind_as_number() -> Result<(), KindAsNumber> {
        Err(KindAsNumber)
    }

    pub fn kind_as_object() -> Result<(), KindAsObject> {
        Err(KindAsObject)
    }

    pub fn kind_that_can_be_missing() -> Result<(), KindOrNone> {
        Err(KindOrNone)
    }

    /// Here and below, a binding cannot call `kind()`.
    pub fn kind_of_a_trait() -> Result<(), KindOfTrait> {
        Err(KindOfTrait)
    }

    pub fn kind_that_is_private() -> Result<(), KindOfItsOwn> {
        Err(KindOfItsOwn)
    }

    pub fn kind_that_needs_more() -> Result<(), KindOfMore> {
        Err(KindOfMore)
    }

    pub fn kind_of_a_box() -> Result<(), KindOfABox> {
        Err(KindOfABox)
    }

    pub fn kind_for_another_type() -> Result<(), KindForOne<u16>> {
        Err(KindForOne(0))
    }

    pub fn kind_that_nothing_prints() -> Result<(), KindWithoutDebug> {
        Err(KindWithoutDebug)
    }

    #[derive(Debug)]
    pub struct HTTPParseError;
    implement_error!(HTTPParseError);

    #[derive(Debug)]
    pub struct KindAsText;
    implement_error!(KindAsText);

    impl KindAsText {
        pub fn kind(&self) -> &'static str {
            "Broken"
        }
    }

    #[derive(Debug)]
    pub struct KindThatChanges;
    implement_error!(KindThatChanges);

    impl KindThatChanges {
        pub fn kind(&mut self) -> String {
            String::new()
        }
    }

    #[derive(Debug)]
    pub struct KindAsNumber;
    implement_error!(KindAsNumber);

    impl KindAsNumber {
        pub fn kind(&self) -> u32 {
            0
        }
    }

    pub enum Words {
        Broken,
    }

    impl std::fmt::Debug for Words {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("something is broken")
        }
    }

    #[derive(Debug)]
    pub struct KindWithWords;
    implement_error!(KindWithWords);

    impl KindWithWords {
        pub fn kind(&self) -> Words {
            Words::Broken
        }
    }

    #[derive(Debug)]
    pub struct KindAsObject;
    implement_error!(KindAsObject);

    impl KindAsObject {
        pub fn kind(&self) -> Vec<u32> {
            vec![4, 2]
        }
    }

    #[derive(Debug)]
    pub struct KindOfTrait;
    implement_error!(KindOfTrait);

    pub trait HasKind {
        fn kind(&self) -> &'static str;
    }

    impl HasKind for KindOfTrait {
        fn kind(&self) -> &'static str {
            "Broken"
        }
    }

    #[derive(Debug)]
    pub struct KindOrNone;
    implement_error!(KindOrNone);

    impl KindOrNone {
        pub fn kind(&self) -> Option<&'static str> {
            None
        }
    }

    #[derive(Debug)]
    pub struct KindOfItsOwn;
    implement_error!(KindOfItsOwn);

    impl KindOfItsOwn {
        #[expect(dead_code)]
        fn kind(&self) -> &'static str {
            "Broken"
        }
    }

    #[derive(Debug)]
    pub struct KindOfMore;
    implement_error!(KindOfMore);

    impl KindOfMore {
        pub fn kind(&self, _: u32) -> &'static str {
            "Broken"
        }
    }

    #[derive(Debug)]
    pub struct KindOfABox;
    implement_error!(KindOfABox);

    impl KindOfABox {
        pub fn kind(self: Box<Self>) -> &'static str {
            "Broken"
        }
    }

    #[derive(Debug)]
    pub struct KindForOne<T>(pub T);
    implement_error!(KindForOne<u8>);
    implement_error!(KindForOne<u16>);

    impl KindForOne<u8> {
        pub fn kind(&self) -> &'static str {
            "Broken"
        }
    }

    pub struct Unprintable;

    #[derive(Debug)]
    pub struct KindWithoutDebug;
    implement_error!(KindWithoutDebug);

    impl KindWithoutDebug {
        pub fn kind(&self) -> Unprintable {
            Unprintable
        }
    }
}

/// Rust lets the caller choose a type. A script has numbers and texts.
pub mod chosen {
    use std::{ops::Mul, time::Duration};

    pub fn both(_: impl ToString) {}

    pub fn one_of_each(_: impl Into<f64>, _: impl AsRef<str>) {}

    pub fn number<T: Into<f64>>(value: T) -> f64 {
        value.into()
    }

    pub fn text<P: AsRef<str>>(_: P) {}

    pub fn requires_static_type<T: 'static>(_: T) {}

    /// Only `str` fits behind the reference.
    pub fn text_behind_a_reference<T: AsRef<str> + ?Sized>(text: &T) -> usize {
        text.as_ref().len()
    }

    pub fn any_text_behind_a_reference(_: &(impl AsRef<str> + ?Sized)) {}

    /// `str` does not fit here.
    pub fn behind_a_reference<T: AsRef<str>>(_: &T) {}

    /// A `str` is not enough here, so it is no reason to leave one out.
    pub fn and_a_bool<T>(_: &T, _: bool) {}

    pub fn in_an_option<T>(value: T) -> Option<(T, [T; 0])> {
        Some((value, []))
    }

    /// The object is for values of any type, whatever the other argument is.
    pub fn in_an_object<T>(_: T, _: Vec<T>) {}

    pub fn as_an_error<T>(value: T) -> Result<(), T> {
        Err(value)
    }

    /// The same type each time, and it comes back.
    pub fn twice<T: PartialOrd>(a: T, b: T) -> T {
        if a < b { a } else { b }
    }

    pub fn two<T, U>(_: T, _: U) -> Result<T, super::errors::HTTPParseError> {
        Err(super::errors::HTTPParseError)
    }

    pub fn none<I: Iterator>(_: I) {}

    /// Both choices fit. It is the other argument that neither call can have.
    pub fn and_keeps_a_text<T>(_: T, _: &'static str) {}

    /// Another type can still fit: rustc accepts a `Duration`, which can be multiplied in one way only.
    pub fn times<T: Mul<U, Output = T>, U>(_: T) {}

    pub fn a_duration_fits() {
        times(Duration::ZERO);
    }

    /// No type helps here.
    pub fn error_that_is_none<T: AsRef<str>>(_: T) -> Result<u32, super::not_yet::Object> {
        Ok(0)
    }

    pub struct Holder<T>(T);

    impl<T: Copy> Holder<T> {
        pub fn look_at(_: T) {}
    }
}

/// The tests describe the crate with the features `on` and `off`, but compile it with `on` only.
pub mod features {
    #[cfg(feature = "on")]
    #[doc(cfg(feature = "on"))]
    pub fn is_on() {}

    #[cfg(feature = "off")]
    #[doc(cfg(feature = "off"))]
    pub fn is_off() {}

    /// Not every crate tells the condition.
    #[cfg(feature = "off")]
    pub mod module_that_is_off {
        pub fn inside() {}
        pub struct Object;
        /// # Safety
        /// None.
        pub unsafe fn unsafe_function() {}
    }

    /// Only the modules are always there.
    pub mod name {}
    #[cfg(feature = "off")]
    pub fn name() {}
    pub mod module_or_constant {}
    #[cfg(feature = "off")]
    #[expect(non_upper_case_globals)]
    pub const module_or_constant: u32 = 0;

    /// Only the functions are always there.
    #[cfg(feature = "off")]
    pub mod module_or_function {
        pub fn inside() {}
    }
    pub fn module_or_function() {}
    #[cfg(feature = "off")]
    pub struct TypeOrFunction {}
    #[expect(non_snake_case)]
    pub fn TypeOrFunction() {}
    #[cfg(feature = "off")]
    pub enum EnumOrFunction {}
    #[expect(non_snake_case)]
    pub fn EnumOrFunction() {}

    pub struct Always;

    impl Always {
        #[cfg(feature = "off")]
        pub fn is_off(_: impl ToString) {}
        /// No script can call this one, so only its path is asked about. So it is below.
        #[cfg(feature = "off")]
        pub fn is_off_and_a_method(&self) {}
        #[cfg(feature = "off")]
        pub const IS_OFF: u32 = 0;
    }

    pub trait AlwaysATrait {
        #[cfg(feature = "off")]
        fn is_off(&self);
        fn is_on(&self);
        #[cfg(feature = "off")]
        const IS_OFF: u32;
        const IS_ON: u32;
        #[cfg(feature = "off")]
        type IsOff;
        type IsOn;
    }

    /// There is no path to a field in source, but rustc knows which ones a type has.
    pub struct WithFields<T> {
        #[cfg(feature = "off")]
        pub is_off: u32,
        pub is_on: T,
    }
    pub struct WithNumbers(pub u32, #[cfg(feature = "off")] pub u32);
    pub union OneField {
        #[cfg(feature = "off")]
        pub is_off: u32,
        pub is_on: u32,
    }
    pub enum InAVariant {
        Fields {
            #[cfg(feature = "off")]
            is_off: u32,
            is_on: u32,
        },
        #[cfg(feature = "off")]
        IsOff { inside: u32 },
    }

    #[cfg(feature = "on")]
    #[doc(cfg(feature = "on"))]
    impl Always {
        #[doc(cfg(windows))]
        pub fn is_on() {}
    }

    /// rustdoc writes `1.0.0` for this.
    #[doc(cfg(version("1.0")))]
    pub fn condition_that_rustc_cannot_read() {}
}

/// The rules leave these out for good: they need unsafe code, a special processor, or a value that nobody
/// has.
pub mod never {
    /// # Safety
    /// None.
    pub unsafe fn unsafe_function() {}

    /// Not every processor has these features. rustc knows both on x86_64 and on aarch64, and neoc is only
    /// built for these two. So the sample needs no other function for other processors.
    #[target_feature(enable = "aes")]
    #[target_feature(enable = "sm4")]
    pub fn processor() {}

    pub fn pointer(_: Option<*const u8>) {}

    pub fn no_value(_: !) {}

    pub static mut CHANGES: u32 = 0;

    unsafe extern "C" {
        pub static UNKNOWN: u32;
    }
}

/// Only rustc refuses these, when it sees the call.
pub mod refused {
    use std::collections::BTreeMap;

    pub fn names_a_type<T: Default>() -> usize {
        size_of::<T>()
    }

    pub struct Sized<const N: usize>;

    impl<const N: usize> Sized<N> {
        pub fn size() -> usize {
            N
        }
    }

    pub fn keeps_a_text(_: &'static str) {}

    type Nested<T> = BTreeMap<String, BTreeMap<String, BTreeMap<String, T>>>;

    /// The message names the whole type, however long it is.
    pub fn never_holds()
    where
        for<'x> Nested<Nested<Nested<&'x str>>>: Copy,
    {
    }

    pub trait Rare {}
    impl Rare for &'static str {}

    /// rustc says of one function that it exists, and of the other that it was found for another type.
    /// The crate has both.
    pub struct Picky<'a>(&'a str);

    impl<'a> Picky<'a>
    where
        &'a u8: Rare,
    {
        pub fn needs_a_rare_number() {}
    }
    impl<'a> Picky<'a>
    where
        for<'x> &'x str: Rare,
    {
        pub fn needs_every_text() {}
    }
    /// Here rustc has more than one other type to tell.
    pub struct PickyTwice<'a, T>(&'a str, T);

    impl<'a> PickyTwice<'a, u8>
    where
        for<'x> &'x str: Rare,
    {
        pub fn needs_every_text() {}
    }
    impl<'a> PickyTwice<'a, u16>
    where
        for<'x> &'x str: Rare,
    {
        pub fn needs_every_text() {}
    }

    /// The call is refused, so it does not matter that the error does not implement `Error`.
    pub fn with_a_wrong_error_too<'a>(_: &'a str) -> Result<(), super::not_yet::Object>
    where
        &'a u8: Rare,
    {
        Ok(())
    }

    /// Two types have a function of this name.
    pub struct Two<T>(T);

    impl Two<u8> {
        pub fn count() -> u32 {
            0
        }
    }
    impl Two<u16> {
        pub fn count() -> u32 {
            0
        }
    }
}

pub mod not_yet {
    use std::path::{Path, PathBuf};

    pub fn any_value<T>(_: Vec<T>) {}

    pub fn any_value_as_result<T: std::str::FromStr>(text: &str) -> Option<T> {
        text.parse().ok()
    }

    /// Unlike for `&T`, a text does not fit.
    pub fn any_value_to_change<T>(_: &mut T) {}

    pub fn option_to_change(_: &mut Option<u32>) {}

    /// A script only sees the object, and not what it is made of.
    pub fn of_fixed_types(_: Vec<(bool, Option<&'static [char]>)>) {}

    /// What is not a fixed type counts, however deep it is.
    pub fn any_value_deep_in_an_object(_: Vec<Vec<impl Copy>>) {}

    pub fn trait_object_in_an_object(_: Box<dyn ToString>) {}

    pub fn implementors_in_an_object() -> Vec<impl Copy> {
        vec![0]
    }

    pub fn associated_in_an_object<I: Iterator>(_: Vec<I::Item>, _: &I) {}

    pub fn undescribed_in_an_object(_: Vec<std::io::Result<()>>) {}

    pub fn trait_object(_: &dyn ToString) {}

    pub fn implementor() -> impl Copy {}

    pub fn associated<I: Iterator>(mut items: I) -> Option<I::Item> {
        items.next()
    }

    pub fn callback<F: Fn(u32) -> u32>(_: F) {}

    pub fn callback_after_where<F>(_: F)
    where
        F: for<'x> Fn(&'x str) -> &'x str,
    {
    }

    pub fn callback_in_place(_: impl FnOnce()) {}

    pub fn callback_object(_: &mut dyn FnMut(u32)) {}

    pub fn callback_pointer(_: fn()) {}

    pub fn callback_in_a_box(_: Box<dyn Fn(u32)>) {}

    pub fn changes_a_number(_: &mut u32) {}

    pub fn changes_a_text(_: &mut str) {}

    pub fn borrows_a_text_twice(_: &&str) {}

    pub fn borrows_an_owned_text(_: &String) {}

    pub fn slice(_: &[u32]) {}

    pub fn tuple() -> (u32, u32) {
        (0, 0)
    }

    pub fn optional(_: Option<u32>) {}

    pub fn optional_and_never_there() -> Option<!> {
        None
    }

    pub struct Grid<const SIZE: usize>;

    pub fn generic_with_a_number(_: Grid<3>) {}

    pub type OptionalRow<const LENGTH: usize, T> = Option<[T; LENGTH]>;

    pub fn alias_with_a_number(_: OptionalRow<3, bool>) {}

    pub fn nested(_: Result<u32, u32>) {}

    pub fn boolean() -> bool {
        true
    }

    pub fn character(_: char) {}

    pub fn owned(_: String) {}

    pub fn paths(_: &Path) -> PathBuf {
        PathBuf::new()
    }

    pub fn small(_: f32) {}

    pub fn wide(_: u128) {}

    pub fn number_as_error() -> Result<u32, u32> {
        Ok(0)
    }

    pub fn undescribed_result() -> std::io::Result<()> {
        Ok(())
    }

    pub fn undescribed_error() -> Result<(), std::ffi::c_int> {
        Ok(())
    }

    /// This one and the next two implement `Error`, but have no name to make a code of.
    pub fn any_error<E: std::error::Error>() -> Result<(), E> {
        Ok(())
    }

    pub fn some_error() -> Result<(), impl std::error::Error> {
        Err(super::errors::HTTPParseError)
    }

    pub fn associated_error<T: std::str::FromStr>(_: &str) -> Result<(), T::Err>
    where
        T::Err: std::error::Error,
    {
        Ok(())
    }

    pub fn tuple_as_error() -> Result<(), (u32, u32)> {
        Ok(())
    }

    struct Hidden;

    /// rustdoc leaves the type out.
    pub fn private_type(_: Hidden) {}

    pub fn nothing_as_error() -> Result<u32, ()> {
        Ok(0)
    }

    pub fn text_as_error() -> Result<bool, String> {
        Ok(true)
    }

    pub fn object_as_error() -> Result<(), Object> {
        Ok(())
    }

    /// `serde_json` alone does not read types that are nested as deep as those of `typenum`.
    pub type Deep = nested!(----------------------------------------------------------------);
    pub fn deep(_: Deep) {}

    /// Each `Twice` doubles what is in it, and nobody writes a type of so many parts.
    pub type Twice<T> = (T, T);
    pub type Often<T> = Twice<Twice<Twice<Twice<Twice<T>>>>>;
    pub fn big(_: Often<u8>) {}
    pub fn too_big(_: Often<Often<u8>>) {}

    unsafe extern "C" {
        pub safe fn any_number_of_arguments(_: i32, ...);
    }

    pub async fn later() {}

    #[rustfmt::skip]
    pub fn many(_: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8) {}

    pub const CONSTANT: u32 = 0;
    pub static STATIC: u32 = 0;

    pub struct Page;

    impl Page {
        /// The path is there, but nobody can compute the value.
        pub const FOR_16_BITS: () = assert!(size_of::<usize>() == 2);
    }
    pub type Alias = u32;

    /// A Luau table has one place for both.
    pub mod shared {}
    pub fn shared() {}

    pub trait Trait {
        const CONSTANT: u32;
        type Type;
        fn method(&self);
    }

    pub struct Object {
        pub field: u32,
        #[expect(dead_code)]
        private: u32,
    }

    impl Object {
        pub fn consumed(self) {}
    }

    pub enum Choice {
        Unit,
        Holds(u32),
        Names { field: u32 },
    }

    pub union Overlap {
        pub whole: u32,
    }
}

/// Each module and type in here has one signature, written in two ways. So both get the same answer.
pub mod written_in_two_ways {
    pub mod any_value {
        pub fn unnamed(_: impl ToString) {}
        pub fn named<T: ToString>(_: T) {}
    }

    pub mod any_value_behind_a_reference {
        pub fn unnamed(_: &(impl AsRef<str> + ?Sized)) {}
        pub fn named<T: AsRef<str> + ?Sized>(_: &T) {}
    }

    pub mod any_value_in_an_object {
        pub fn unnamed(_: Vec<impl ToString>) {}
        pub fn named<T: ToString>(_: Vec<T>) {}
    }

    pub mod any_value_in_an_option {
        pub fn unnamed(_: Option<impl ToString>) {}
        pub fn named<T: ToString>(_: Option<T>) {}
    }

    pub mod any_value_deep_inside {
        pub fn unnamed(_: Option<Vec<(bool, &impl ToString)>>) {}
        pub fn named<T: ToString>(_: Option<Vec<(bool, &T)>>) {}
    }

    pub mod bound {
        pub fn at_the_name<T: Into<f64>>(_: T) {}
        pub fn after_where<T>(_: T)
        where
            T: Into<f64>,
        {
        }
    }

    pub mod lifetime_of_an_object {
        pub struct Line<'a>(pub &'a str);
        pub fn left_out(_: Line) {}
        pub fn written_out(_: Line<'_>) {}
    }

    pub mod names_in_another_order {
        pub fn forwards<A: Default, B: Default>(_: A, _: B) {}
        pub fn backwards<B: Default, A: Default>(_: B, _: A) {}
    }

    pub mod callback {
        pub fn unnamed(_: impl Fn(u32)) {}
        pub fn named<F: Fn(u32)>(_: F) {}
    }

    pub mod callback_in_an_object {
        pub fn unnamed(_: Vec<impl Fn(u32)>) {}
        pub fn after_where<F>(_: Vec<F>)
        where
            F: Fn(u32),
        {
        }
    }

    pub mod alias {
        pub type Names<T> = Option<Vec<(T, String)>>;
        pub fn by_its_name(_: Names<impl ToString>) {}
        pub fn written_out(_: Option<Vec<(impl ToString, String)>>) {}
    }

    pub mod default_of_an_object {
        use std::{collections::HashMap, hash::RandomState};

        pub fn left_out<T>(_: HashMap<T, T>) {}
        pub fn written_out<T>(_: HashMap<T, T, RandomState>) {}
    }

    pub mod many_parts {
        use super::super::not_yet::Often;

        pub type Same<T> = T;
        pub fn by_itself(_: Often<(u8, u8, u8, u8)>) {}
        pub fn through_an_alias(_: Same<Often<(u8, u8, u8, u8)>>) {}
    }

    pub mod result_of_an_alias {
        use super::super::errors::HTTPParseError;

        pub type Outcome<T = String> = Result<T, HTTPParseError>;
        pub fn by_its_name() -> Outcome<u32> {
            Ok(0)
        }
        pub fn written_out() -> Result<u32, HTTPParseError> {
            Ok(0)
        }
    }

    pub struct Holder<F>(pub F);

    impl<F: Fn(u32)> Holder<F> {
        pub fn as_itself(callback: F) -> Self {
            Self(callback)
        }
        pub fn by_its_name(callback: F) -> Holder<F> {
            Self(callback)
        }
    }
}

#[macro_export]
macro_rules! nothing {
    () => {};
}

mod private {
    pub fn reachable() {}
    /// The function of this name in the root hides this one there. rustc could not tell the two apart.
    pub fn hidden_by_the_other() {}
    pub enum Direction {
        Up { steps: u32 },
    }
    pub mod looks_back {
        pub use super::super::private_loop;
    }
}
pub use private::*;

pub fn hidden_by_the_other() {}

pub mod directions {
    pub use crate::private::Direction::*;
}

/// Modules that offer each other.
pub mod private_loop {
    pub use crate::private::looks_back;
}

/// `inner` takes over what is around it, and that takes over `inner`.
pub mod glob_back {
    pub mod inner {
        pub use super::*;
        pub fn inside() {}
    }
    pub use self::inner::*;
    pub fn around() {}
}

/// Not even Rust knows which `function` and which `module` the `*` bring.
pub mod twice {
    pub use self::{first::*, second::*};

    pub mod first {
        pub fn function() {}
        pub mod module {
            pub fn in_first() {}
        }
    }
    pub mod second {
        pub fn function() {}
        pub mod module {
            pub fn in_second() {}
        }
        /// Only the way through `twice` is ambiguous.
        pub use self::module as renamed;
    }
}

/// Rust does not know which `name` and which `Shape` are meant, but only among the modules and types or
/// among the values. The others can be used.
pub mod twice_in_one_namespace {
    pub use self::{first::*, second::*};

    mod first {
        pub mod name {}
        pub fn name() {}

        pub use std::println as also_a_macro;
        pub fn also_a_macro() {}

        pub struct Shape {}
        impl Shape {
            pub fn count() -> u32 {
                0
            }
        }
        #[expect(non_snake_case)]
        pub fn Shape<T: ToString>(_: T) {}
    }
    mod second {
        pub mod name {}
        pub use std::print as also_a_macro;
        #[expect(non_snake_case)]
        pub fn Shape<T: ToString>(_: T) {}
    }
}

/// Neither path to `behind::one` works, and rustc has a reason for each.
pub mod refused_twice {
    pub mod by_its_name {
        pub use super::{behind::*, in_the_way::*};
    }
    pub mod by_another_name {
        pub use super::{in_the_way::*, renamed::*};
    }

    mod behind {
        pub fn one() {}
    }
    mod renamed {
        pub use super::behind::one as other;
    }
    mod in_the_way {
        pub fn one() {}
        pub fn other() {}
    }
}

/// Two ways to one item are no clash.
pub mod one_item_twice {
    pub use self::{first::*, second::*};

    pub mod first {
        pub fn same() {}
    }
    pub mod second {
        pub use super::first::same;
    }
}

/// Each of two ways to one item is enough, so only the condition that both have must hold.
pub mod either_way {
    #[doc(cfg(feature = "first"))]
    #[doc(cfg(windows))]
    pub use self::first::*;
    #[doc(cfg(feature = "second"))]
    #[doc(cfg(windows))]
    pub use self::second::*;

    mod first {
        pub use super::second::same;
    }
    mod second {
        pub fn same() {}
    }
}

/// Only the function tells the condition, and not the `use`.
pub mod condition_of_the_item {
    pub use self::private::function;

    mod private {
        #[doc(cfg(windows))]
        pub fn function() {}
    }
}

/// The way without a condition leads through more `*`, and `same` arrives by it when all have the name.
pub mod late_way {
    pub use self::both::*;

    mod both {
        #[doc(cfg(windows))]
        pub use super::source::*;
        pub use super::first::*;
    }
    mod first {
        pub use super::second::*;
    }
    mod second {
        pub use super::third::*;
    }
    mod third {
        pub use super::source::*;
    }
    mod source {
        pub fn same() {}
    }
}

/// What is inside a module is listed under the first of its names.
pub mod two_names {
    pub use self::longer::module as b;
    pub use self::longer::module as a;

    pub mod longer {
        pub mod module {
            pub fn inside() {}
        }
    }
}

/// Rust knows a function from a module or a type, but a Luau table does not. So neither name is hidden,
/// and the functions need another path.
pub mod function_and_table {
    pub use self::functions::*;

    pub mod functions {
        pub fn name() {}
        #[expect(non_snake_case)]
        pub fn Type() {}
    }
    pub mod name {
        pub fn inside() {}
    }
    pub struct Type<T> {
        pub value: T,
    }
}

/// What the module names itself hides what `*` brings, so this is no clash.
pub mod hidden_by_public {
    pub use self::functions::*;

    pub mod functions {
        pub fn name() {}
    }
    pub fn name() {}
}

/// What the module has for itself hides what `*` brings, so nobody else can use these names here.
pub mod hidden_by_private {
    pub use self::functions::*;
    #[expect(unused_imports)]
    use std::{mem as only_a_module, mem::take as private_use};

    pub mod functions {
        pub fn private() {}
        pub fn private_use() {}
        /// Hidden, but the function is not.
        pub mod only_a_module {}
        pub fn only_a_module() {}
    }
    #[expect(dead_code)]
    fn private() {}
}

/// A constructor is a value, so it hides the function that `*` brings. What has braces has none, so the
/// function is there too.
pub mod hidden_by_constructors {
    pub use self::{
        Shape::{Circle, Cube, Square},
        functions::*,
    };

    #[expect(non_camel_case_types)]
    pub struct unit;
    #[expect(non_camel_case_types)]
    pub struct tuple(pub u8);
    #[expect(non_camel_case_types)]
    pub struct braces {}
    pub enum Shape {
        Circle,
        Square(f64),
        Cube {},
    }
    /// Only `base` can use their constructors, so the functions are here.
    pub use base::text::{Unfinished, Voice};

    #[expect(non_snake_case)]
    pub mod functions {
        pub fn Unfinished() {}
        pub fn Voice() {}
        pub fn unit() {}
        pub fn tuple() {}
        pub fn braces() {}
        pub fn Circle() {}
        pub fn Square() {}
        pub fn Cube() {}
    }
}

/// `as _` gives no name.
pub mod nameless {
    pub use self::hidden::OnlyForItsMethods as _;

    mod hidden {
        pub trait OnlyForItsMethods {}
    }
}

/// Two versions of `prices`, and the file of the new one is given. It does not say which one it is of.
pub mod versions {
    pub use new::price as new_price;
    pub use old::price as old_price;
    pub extern crate old as old_version;

    pub use hashbrown::capacity;
}

/// The file of `std` is not given to the bindgen.
pub mod unresolved {
    /// `swap` is known to be a function and `fs` a module. So the function `swap` is hidden, but not
    /// the function `fs`.
    pub mod name {
        pub use self::local::*;
        pub use std::{fs, mem::swap};

        pub mod local {
            pub fn swap() {}
            pub fn fs() {}
        }
    }
    /// A macro is one wherever it is from.
    pub use std::println;

    /// rustdoc leaves out what is in here, also where another path leads to it.
    #[doc(hidden)]
    pub mod left_out {
        pub mod module {
            pub fn inside() {}
        }
        pub fn name() {}
        pub struct Type {}
    }
    pub use self::left_out::module as without_contents;

    /// rustdoc does not say that this `name` is a function. So it does not hide the module.
    pub mod of_any_kind {
        pub use self::local::*;
        pub use super::left_out::name;

        pub mod local {
            pub mod name {
                pub fn inside() {}
            }
        }
    }

    /// rustdoc does not say that this `Type` is a type, so the function `Type` is listed too. So is `name`
    /// of `local`, which is hidden, and rustc cannot tell us that it calls the other one.
    pub mod of_the_same_name {
        pub use self::local::*;
        pub use super::left_out::{Type, name};

        pub mod local {
            #[expect(non_snake_case)]
            pub fn Type() {}
            pub fn name() {}
        }
    }

    /// What the second `*` brings could have any name. rustc knows.
    pub mod glob {
        pub use self::local::*;
        pub use std::mem::*;

        pub mod local {
            pub fn align_of() {}
            pub fn other() {}
        }
    }
}

pub mod like_a_method {
    pub use base::bool::count;
}

/// rustdoc tells only the names here, and the second one is that of another type.
pub mod renamed_primitives {
    pub use self::names::bool as not_bool;
    pub use bool as flag;

    mod names {
        pub use char as bool;
    }
}

pub extern crate base as whole_crate;
/// The file of this one is not given to the bindgen.
pub extern crate core;
pub extern crate self as itself;

pub mod renamed {
    pub use crate::offered::nothing as nought;
    pub use crate::offered::nothing as end;
    pub use base as used_crate;
    /// Both crates list the primitive type `array`, and it still has its own name only once.
    pub use hashbrown as other_crate;
}
