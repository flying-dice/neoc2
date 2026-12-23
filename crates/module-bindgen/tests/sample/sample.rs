//! One public item of each case that the rules tell apart.
#![feature(doc_cfg, insides)]

pub use base::{insides, primitive, text};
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

/// Offered.
pub mod offered {
    /// Names that Rust or Luau only takes with something around them.
    pub mod names {
        pub fn end() {}
        pub fn repeat() {}
        pub fn grüße() {}
        pub fn r#loop() {}
        pub fn r#gen() {}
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

    pub fn nothing() {}

    pub fn ends() -> ! {
        panic!()
    }

    pub fn with_a_fixed_code(_: &str) -> Result<u32, HTTPParseError> {
        Err(HTTPParseError)
    }

    pub fn with_a_kind_through_an_alias() -> base::Outcome<()> {
        Err(base::Failure)
    }

    pub fn with_a_kind_as_text() -> Result<(), KindAsText> {
        Err(KindAsText)
    }

    pub fn with_a_kind_that_is_no_name() -> Result<(), KindAsNumber> {
        Err(KindAsNumber)
    }

    pub fn with_a_kind_that_is_no_method() -> Result<(), KindOfAnother> {
        Err(KindOfAnother)
    }

    pub fn with_a_kind_that_takes_a_box() -> Result<(), KindOfABox> {
        Err(KindOfABox)
    }

    pub fn with_a_kind_for_a_processor() -> Result<(), KindForProcessor> {
        Err(KindForProcessor)
    }

    pub fn with_a_kind_that_changes_it() -> Result<(), KindThatChanges> {
        Err(KindThatChanges)
    }

    pub fn with_an_error_of_any_size() -> Result<(), Full<4>> {
        Err(Full)
    }

    pub fn with_defaults_of_an_alias() -> Outcome {
        Ok(0)
    }

    pub type Outcome<T = u32, E = HTTPParseError> = Result<T, E>;

    pub fn with_an_alias_of_an_error() -> Result<(), ParseError> {
        Ok(())
    }

    pub type ParseError = HTTPParseError;

    pub fn with_an_error_that_borrows(text: &str) -> Result<&str, Unreadable<'_>> {
        Err(Unreadable(text))
    }

    pub fn text_for_ever(_: &str) -> &'static str {
        ""
    }

    pub fn borrows_from_nothing<'a>() -> &'a str {
        ""
    }

    pub fn one_text_outlives_the_other<'a: 'b, 'b>(text: &'a str, _: &'b str) -> &'b str {
        text
    }

    pub extern "C" fn like_c(number: i32) -> i32 {
        number
    }

    pub fn with_a_condition_that_always_holds(_: &str)
    where
        &'static str: Copy,
        String: Clone,
    {
    }

    pub const fn constant() -> u32 {
        0
    }

    #[deprecated]
    pub fn deprecated() {}

    pub fn borrows_through_an_alias<'a>(text: &'a str) -> Lent<'a> {
        text
    }

    pub type Lent<'x> = &'x str;

    pub fn ties_one_type_to_another<I: Iterator<Item = T>, T>(_: I) {}

    pub fn ties_through_an_item<I, T>(_: I)
    where
        I: IntoIterator,
        I::Item: IntoIterator<Item = T>,
    {
    }

    pub fn ties_through_a_known_type<T>()
    where
        Vec<u8>: IntoIterator<Item = T>,
    {
    }

    pub fn ties_through_a_nested_item<I: IntoIterator<Item: IntoIterator<Item = T>>, T>(_: I) {}

    pub fn ties_through_a_reference<L, T: 'static>(_: L)
    where
        for<'a> &'a L: IntoIterator<Item = &'a T>,
    {
    }

    pub fn open<P: AsRef<str>, Q>(_: P, _: P, _: Q, _: impl Copy) {}

    #[doc(cfg(windows))]
    pub fn only_on_windows() {}

    #[derive(Debug)]
    pub struct HTTPParseError;
    implement_error!(HTTPParseError);

    pub type Parsed<T, E = HTTPParseError> = Result<T, E>;

    /// Its `E` is another one than that of the alias.
    pub fn open_beside_a_default<E>(_: E) -> Parsed<u32> {
        Ok(0)
    }

    #[derive(Debug)]
    pub struct KindAsText;
    implement_error!(KindAsText);

    impl KindAsText {
        pub fn kind(&self) -> &'static str {
            "Broken"
        }
    }

    #[derive(Debug)]
    pub struct KindIsPrivate;
    implement_error!(KindIsPrivate);

    #[derive(Debug)]
    enum Why {
        Broken,
    }

    impl KindIsPrivate {
        pub fn kind(&self) -> Why {
            Why::Broken
        }
        pub fn check() -> Result<(), Self> {
            Ok(())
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

    #[derive(Debug)]
    pub struct KindOfAnother;
    implement_error!(KindOfAnother);

    impl KindOfAnother {
        pub fn kind(_error: &Self) -> &'static str {
            "Broken"
        }
        pub fn check() -> Result<(), Self> {
            Ok(())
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
    pub struct KindForProcessor;
    implement_error!(KindForProcessor);

    impl KindForProcessor {
        #[cfg(doc)]
        #[target_feature(enable = "avx2")]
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
    pub struct Full<const N: usize>;

    impl<const N: usize> std::fmt::Display for Full<N> {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Ok(())
        }
    }
    impl<const N: usize> std::error::Error for Full<N> {}

    #[derive(Debug)]
    pub struct Unreadable<'a>(&'a str);
    implement_error!(Unreadable<'_>);

    impl<'a> Unreadable<'a> {
        pub fn length(text: &'a str) -> usize {
            text.len()
        }
    }

    /// Offered for its function.
    pub struct WithFunction;

    impl WithFunction {
        pub fn count() -> u32 {
            0
        }

        pub fn method(&self) {}
    }
}

pub mod never {
    /// # Safety
    /// None.
    pub unsafe fn unsafe_function() {}

    /// Only rustdoc knows the features of every processor.
    #[cfg(doc)]
    #[target_feature(enable = "avx2")]
    pub fn processor() {}

    pub fn pointer(_: Option<*const u8>) {}

    pub fn names_a_type<T: Default>() -> usize {
        size_of::<T>()
    }

    pub fn names_a_type_in_a_bound<T>() -> usize
    where
        Vec<T>: Clone,
    {
        size_of::<T>()
    }

    pub fn names_a_callback<F: Fn()>() -> usize {
        size_of::<F>()
    }

    pub fn names_whose_item<I: Iterator>(_: I::Item) {}

    pub fn names_what_a_known_type_is_made_from<T>() -> f64
    where
        f64: From<T>,
    {
        0.0
    }

    pub fn names_what_a_known_type_is_multiplied_with<T>()
    where
        f64: std::ops::Mul<T, Output = T>,
    {
    }

    pub type ItemOf<I> = <I as Iterator>::Item;
    pub type MaybeItemOf<I, Unused = u8> = (Option<ItemOf<I>>, Unused);

    pub fn names_whose_item_through_an_alias<I: Iterator>(_: MaybeItemOf<I>) {}

    pub fn names_which_other_items_are_the_same<I: Iterator<Item = ItemOf<J>>, J: Iterator>(_: I) {}

    pub fn names_whose_item_is_the_result<I: Iterator + Default>() -> Option<I::Item> {
        I::default().next()
    }

    #[derive(Debug)]
    struct Hidden;
    implement_error!(Hidden);

    type AlsoHidden = Hidden;

    pub fn uses_a_private_type(_: Option<&Hidden>) {}

    pub fn private_error() -> Result<u32, AlsoHidden> {
        Ok(0)
    }

    pub struct Sized<const N: usize>;

    impl<const N: usize> Sized<N> {
        pub fn size() -> usize {
            N
        }
    }

    pub fn names_a_constant<const N: usize>(_: [u8; N]) {}

    pub fn names_a_constant_of_the_result<const N: usize>() -> Sized<N> {
        Sized
    }

    pub static mut CHANGES: u32 = 0;
}

pub mod not_yet {
    use std::path::{Path, PathBuf};

    pub fn any_value<T>(value: T) -> T {
        value
    }

    pub fn any_type_that_fits<T: Into<U>, U>(_: T) {}

    pub fn any_type_that_an_item_becomes<I: Iterator<Item: Into<T>>, T>(_: I) {}

    pub fn any_type_that_an_item_becomes_after_where<I: Iterator, T>(_: I)
    where
        I::Item: Into<T>,
    {
    }

    pub fn any_type_that_fits_twice<T: std::ops::Mul<U, Output = U>, U>(_: T) {}

    pub fn any_type_that_can_be_read<T: std::str::FromStr<Err = E>, E>(text: &str) -> Option<T> {
        text.parse().ok()
    }

    pub fn any_type_that_can_be_collected<C: FromIterator<T>, T>() -> C {
        [].into_iter().collect()
    }

    pub fn fixed_generic(_: Vec<u8>) {}

    pub fn trait_object(_: &dyn ToString) {}

    pub fn implementor() -> impl Copy {}

    pub fn associated<I: Iterator>(mut items: I) -> Option<I::Item> {
        items.next()
    }

    pub fn callback<F>(_: F)
    where
        F: Fn(u32) -> u32,
    {
    }

    pub fn callback_for_any_lifetime<F>(_: F)
    where
        F: for<'x> Fn(&'x str) -> &'x str,
    {
    }

    pub fn callback_in_place(_: impl FnOnce()) {}

    pub fn callback_object(_: &mut dyn FnMut(u32)) {}

    pub fn callback_pointer(_: fn()) {}

    pub fn changes_a_number(_: &mut u32) {}

    pub fn borrows_a_text_twice(_: &&str) {}

    pub fn slice(_: &[u32]) {}

    pub fn tuple() -> (u32, u32) {
        (0, 0)
    }

    pub fn optional(_: Option<u32>) {}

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

    pub fn undescribed_error() -> std::io::Result<()> {
        Ok(())
    }

    pub fn text_as_error() -> Result<(), String> {
        Ok(())
    }

    pub fn object_as_error() -> Result<(), Object> {
        Ok(())
    }

    pub fn object_with_a_kind_as_error() -> Result<(), OnlyKind> {
        Ok(())
    }

    /// `Around` is an error if what is in there is one.
    pub fn sometimes_an_error() -> Result<(), Around<Object>> {
        Ok(())
    }

    /// `Defaulted` is an error only if it holds a `u8`.
    pub fn error_by_default() -> Result<(), Defaulted<u16>> {
        Ok(())
    }

    pub fn error_of_one_size() -> Result<(), OnlyFour<5>> {
        Ok(())
    }

    pub fn error_of_two_equal_sizes() -> Result<(), Square<4, 5>> {
        Ok(())
    }

    pub fn error_through_an_alias() -> Result<(), Pair<u8, u8>> {
        Ok(())
    }

    pub fn keeps_a_text(_: &'static str) {}

    pub fn keeps_a_text_through_an_alias(_: Eternal) {}

    pub type Eternal = &'static str;

    pub fn keeps_a_text_by_a_bound<'a: 'b, 'b>(_: &'a str)
    where
        'b: 'static,
    {
    }

    pub fn keeps_a_text_by_a_bound_on_its_type<'a>(_: &'a str)
    where
        &'a str: 'static,
    {
    }

    pub fn needs_a_trait_for_any_lifetime()
    where
        for<'x> &'x str: Copy,
    {
    }

    /// Nothing can call it, but rustc only says so in a call.
    pub fn needs_what_never_holds()
    where
        for<'x> String: Copy,
    {
    }

    pub fn needs_a_trait_for_the_text<'a>(_: &'a str)
    where
        &'a str: Into<&'static str>,
    {
    }

    pub struct Keeper<'a>(pub &'a str);

    impl<'a> Keeper<'a> {
        pub fn keeps_a_text(_: &'a str)
        where
            Self: 'static,
        {
        }

        pub fn needs_a_trait_for_itself()
        where
            Self: Copy,
        {
        }
    }

    unsafe extern "C" {
        pub safe fn any_number_of_arguments(_: i32, ...);
    }

    pub async fn later() {}

    #[rustfmt::skip]
    pub fn many(_: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8) {}

    pub const CONSTANT: u32 = 0;
    pub static STATIC: u32 = 0;
    pub type Alias = u32;

    pub mod shared {}
    pub fn shared() {}

    pub trait Twins {
        type Same;
        #[allow(non_upper_case_globals)]
        const Same: u32;
    }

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

    /// An implementation is counted.
    impl Trait for Object {
        const CONSTANT: u32 = 0;
        type Type = u32;
        fn method(&self) {}
    }

    impl Object {
        pub fn consumed(self) {}
    }

    pub struct OnlyKind;

    impl OnlyKind {
        pub fn kind(&self) -> &str {
            "broken"
        }
    }

    #[derive(Debug)]
    pub struct Around<T>(T);

    impl<T: std::fmt::Display> std::fmt::Display for Around<T> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            self.0.fmt(f)
        }
    }

    impl<T: std::error::Error> std::error::Error for Around<T> {}

    #[derive(Debug)]
    pub struct OnlyFour<const N: usize>;
    implement_error!(OnlyFour<4>);

    #[derive(Debug)]
    pub struct Square<const N: usize, const M: usize>;

    impl<const N: usize> std::fmt::Display for Square<N, N> {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Ok(())
        }
    }
    impl<const N: usize> std::error::Error for Square<N, N> {}

    /// The alias hides that only some of these are errors.
    pub struct Pair<T, U>(T, U);
    pub type SomePairs<T, U> = Pair<Vec<T>, U>;

    impl<T, U> std::fmt::Display for SomePairs<T, U> {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Ok(())
        }
    }
    impl<T, U> std::fmt::Debug for SomePairs<T, U> {
        fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            Ok(())
        }
    }
    impl<T, U> std::error::Error for SomePairs<T, U> {}

    #[derive(Debug)]
    pub struct Defaulted<T = u8>(T);
    implement_error!(Defaulted);

    impl Defaulted {
        pub fn name() -> u32 {
            0
        }
    }
    impl Defaulted<u16> {
        pub fn name() -> u32 {
            0
        }
    }

    /// What a script passes does not live for ever.
    pub struct Keeps<'a>(&'a str);

    impl<'a: 'static> Keeps<'a> {
        pub fn length(text: &'a str) -> usize {
            text.len()
        }
    }

    pub struct Generic<T>(pub T);

    impl<T> Generic<T> {
        pub fn count() -> u32 {
            0
        }
    }

    /// The path of this function does not say which type of `Fixed` it belongs to.
    pub struct Fixed<T>(T);

    impl Fixed<u8> {
        pub fn count() -> u32 {
            0
        }
    }

    pub struct Grid<const N: usize>;

    impl Grid<3> {
        pub fn size() -> usize {
            3
        }
    }

    impl<const N: usize> Grid<N> {
        pub fn length(&self) -> usize {
            N
        }
    }

    pub fn grid_length<const N: usize>(_: Grid<N>) -> usize {
        N
    }

    pub type Row<T, const N: usize> = (T, Grid<N>);

    pub fn row_length<const M: usize>(_: Row<u32, M>) -> usize {
        M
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

/// An implementation is counted unless its trait, with the arguments, or the type it is for names
/// something private. Bounds, and what is inside, do not matter.
pub mod implementations {
    use self::private::{Alias, Hidden, HiddenTrait};

    pub trait Trait<T = ()> {}
    pub struct Public;

    mod private {
        pub struct Hidden;
        pub trait HiddenTrait {}
        pub type Alias = super::Public;
    }

    // These six are counted.
    impl Trait for Public {}
    impl Trait for String {}
    impl<T> Trait for Vec<T> {}
    impl<T: HiddenTrait> Trait for Option<T> {}
    impl Trait<u8> for Alias {}
    impl Iterator for Public {
        type Item = Hidden;
        fn next(&mut self) -> Option<Hidden> {
            None
        }
    }

    // These are not.
    impl Trait for Hidden {}
    impl Trait for &Hidden {}
    impl Trait for [Hidden; 2] {}
    impl Trait for (Hidden, u8) {}
    impl Trait for Box<Hidden> {}
    impl Trait for fn(Hidden) {}
    impl Trait for Box<dyn HiddenTrait> {}
    impl Trait<&Hidden> for Public {}
    impl From<Hidden> for Public {
        fn from(_: Hidden) -> Self {
            Self
        }
    }
    impl HiddenTrait for Public {}
}

#[macro_export]
macro_rules! nothing {
    () => {};
}

mod private {
    pub fn reachable() {}
    /// `sample` declares one of its own.
    pub fn hidden_by_the_other() -> bool {
        true
    }
    pub enum Direction {
        Up,
    }
    pub mod looks_back {
        pub use super::super::offered;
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

/// Not even Rust knows which one `twice::ambiguous` is. Here and below, functions that share a name
/// differ in what they take or give, so that rustc notices a path to the wrong one.
pub mod twice {
    pub use self::{first::*, second::*};

    pub mod first {
        pub fn ambiguous() {}
        pub fn ambiguous_with_a_missing_one() {}
    }
    pub mod second {
        pub fn ambiguous() -> u32 {
            0
        }
        pub fn ambiguous_with_a_missing_one(_: bool) {}
    }
}

/// Modules and types of one name, which make what is in them ambiguous too.
pub mod twice_around {
    pub use self::{first::*, second::*};

    pub mod first {
        pub mod module {
            pub fn in_first() {}
            pub fn in_both() {}
            pub mod deeper {
                pub fn deep() {}
            }
        }
        pub struct Type;
        impl Type {
            pub fn in_first() {}
        }
    }
    pub mod second {
        pub mod module {
            pub fn in_second() {}
            pub fn in_both() -> u32 {
                0
            }
        }
        pub struct Type;
        impl Type {
            pub fn in_second() {}
        }
        /// Only the way through `twice_around` is ambiguous.
        pub use self::module as renamed;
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

/// Rust knows a function from a module, but a Luau table does not.
pub mod function_and_table {
    pub mod function {
        pub fn name() {}
        pub fn name_of_a_type() {}
    }
    pub mod table {
        pub mod name {
            pub fn inside() {}
        }
        #[expect(non_camel_case_types)]
        pub struct name_of_a_type {}
        pub use super::function::{name, name_of_a_type};
    }
}

/// A unit struct and a variant are values too.
pub mod function_and_value {
    pub use self::{function::*, value::*};

    pub mod function {
        #[expect(non_snake_case)]
        pub fn Unit() {}
    }
    pub mod value {
        pub struct Unit;
    }
    pub enum Either {
        Variant,
    }
    impl Either {
        #[expect(non_snake_case)]
        pub fn Variant() {}
    }
}

/// What a module declares hides what `*` brings: here constructors of structs and variants.
#[allow(non_snake_case)]
pub mod constructors {
    pub use self::{Shape::*, functions::*};
    pub use self::Kind::{Listed, ListedWithNames};

    pub mod functions {
        pub fn Unit() {}
        pub fn Tuple() {}
        pub fn Private() {}
        pub fn WithNames() {}
        pub fn UnitVariant() {}
        pub fn VariantWithNames() {}
        pub fn Listed() {}
        pub fn ListedWithNames() {}
    }
    pub struct Unit;
    pub struct Tuple(pub u32);
    pub struct Private(#[expect(dead_code)] u32);
    pub struct WithNames {}
    pub enum Shape {
        UnitVariant,
        VariantWithNames {},
    }
    pub enum Kind {
        Listed(u32),
        ListedWithNames {},
    }
}

/// `as _` gives no name.
pub mod nameless {
    pub use self::inner::function as _;

    pub mod inner {
        pub fn function() {}
        pub use super::super::not_yet::Trait as _;
    }
}

/// `sample` offers these modules only by `*`, so nothing else leads to what is ambiguous.
mod ambiguous {
    pub mod first {
        pub fn only_ambiguous(_: u8) {}
    }
    pub mod second {
        pub fn only_ambiguous(_: i8) {}
    }
}
pub use ambiguous::{first::*, second::*};

/// Inside the crate, `both` and `upper` name two functions each. So they are ambiguous for others too,
/// although those can only use one of them.
pub mod ambiguous_inside {
    mod first {
        pub(crate) fn both() {}
        pub(super) fn upper() {}
        fn own() {}
    }
    mod second {
        pub fn both() {}
        pub fn upper() {}
        pub fn own() {}
    }
    pub use first::*;
    pub use second::*;
}

pub mod hidden_by_private {
    pub use self::functions::*;

    pub mod functions {
        pub fn private() {}
        pub fn only_for_the_crate() {}
        pub fn private_type() {}
    }
    #[expect(dead_code)]
    fn private() {}
    #[expect(dead_code)]
    pub(crate) fn only_for_the_crate() {}
    #[expect(dead_code, non_camel_case_types)]
    struct private_type;
}

/// `inner` takes over what is around it.
pub mod glob_back {
    pub mod inner {
        mod functions {
            pub fn in_both(_: u8) {}
        }
        pub use self::functions::*;
        pub use super::*;
    }
    pub fn in_both(_: i8) {}
}

/// A module hides the struct, which must not hide what is in the module.
pub mod module_over_struct {
    pub mod name {
        pub fn inside() {}
    }
    mod structs {
        #[expect(non_camel_case_types)]
        pub struct name;
    }
    pub use self::structs::*;
}

/// What is declared hides a `use` that comes with `*`. rustdoc tells nothing about what the second one
/// leads to, not even its kind.
pub mod hidden_import {
    pub fn declared(_: u8) {}
    pub fn declared_too(_: u8) {}
    mod imports {
        mod functions {
            pub fn declared(_: i8) {}
        }
        #[doc(hidden)]
        mod left_out {
            pub fn declared_too(_: i8) {}
        }
        pub use self::{functions::declared, left_out::declared_too};
    }
    pub use self::imports::*;
}

/// The file of `std` is not given to the bindgen.
pub mod unresolved {
    /// Only the kind is known: `swap` is a function and `fs` a module. Each hides what `*` brings of
    /// its own kind, so not the function `fs`. Nothing hides `other`.
    pub mod name {
        pub use self::local::*;
        pub use std::{fs, mem::swap};

        pub mod local {
            pub fn swap() {}
            pub fn fs() {}
            pub mod fs {
                pub fn inside() {}
            }
            pub fn other() {}
        }
    }
    /// What `*` leads to could have any name.
    pub mod glob {
        pub use self::{local::*, more::*};

        pub mod local {
            pub fn align_of() {}
            pub mod module {
                pub fn inside() {}
            }
        }
        pub mod more {
            pub use std::mem::*;
            pub fn declared() {}
        }
        pub fn declared_around() {}
    }
}

/// No path here has the name of the type that it leads to.
pub mod renamed_primitives {
    pub use base::primitive::never as not_never;
    pub use bool as flag;
    pub use names::yes_or_no as through_a_module;
    pub use self::names::inside::still as through_two_modules;
    pub use crate::renamed_primitives::names::inside::still as from_the_root;

    mod names {
        pub use bool as yes_or_no;

        pub mod inside {
            pub use super::yes_or_no as still;
        }
    }
}

/// Nobody can say which of the two versions of `prices` a name means: rustdoc only tells the name of
/// the crate.
pub mod versions {
    pub use new::price as new_price;
    pub use old::price as old_price;

    pub fn sum(_: old::Amount) -> new::Amount {
        true
    }
    pub extern crate old as old_version;

    /// `std` has a crate of this name for itself, which no signature can mean.
    pub use hashbrown::price as other_price;
}

mod around {
    /// `sample` declares one of its own, but `inner` offers this one.
    pub fn hidden_only_outside() -> u32 {
        0
    }
    pub mod inner {
        pub use super::*;
    }
}
pub use around::*;
pub fn hidden_only_outside() {}

pub extern crate base as whole_crate;
/// The file of this one is not given to the bindgen.
pub extern crate core;
pub extern crate self as itself;

/// A `use` of a whole crate.
pub mod crates {
    pub use base as used_crate;
}

pub mod renamed {
    pub use crate::offered::nothing as nought;
    pub use crate::offered::nothing as end;
}
