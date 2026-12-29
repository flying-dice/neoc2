//! What a script gets for a signature.
#![feature(never_type)]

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

    pub async fn later() {}

    pub async fn borrows_for_later<'a>(text: &'a str, _: &str) -> &'a str {
        text
    }

    pub async fn never_later() -> ! {
        std::future::pending().await
    }

    /// The types only have names that Luau takes.
    pub fn parameters(end: f64, _: f64, größe: f64, r#type: f64) -> f64 {
        end + größe + r#type
    }

    #[doc = "Luau ends a comment here,\rnot_a_name: string,"]
    #[doc = "two spaces are a line break,  "]
    #[doc = "and here,\0not_a_name: string,"]
    pub fn ends_of_comments() {}

    pub fn yes_or_no(answer: bool) -> bool {
        !answer
    }

    pub fn bytes(text: &[u8]) -> Vec<u8> {
        text.to_vec()
    }

    pub fn several_texts() -> Vec<String> {
        vec!["pears".to_owned(), "apples".to_owned()]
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

/// A script passes a value or `nil`, or a table of texts.
pub mod optional_and_lists {
    pub fn number(_: Option<u32>) {}

    pub fn whole_number(_: Option<u64>) {}

    pub fn text(text: Option<&str>) -> Option<&str> {
        text
    }

    pub fn texts(_: Vec<&str>) {}

    pub fn bytes(_: Vec<&[u8]>) {}

    pub fn maybe_texts(_: Option<Vec<&str>>) {}

    /// Numbers do not come in a list yet.
    pub fn any_list<T>(_: Vec<T>) {}

    pub fn list_then_one<T>(_: Vec<T>, _: T) {}

    pub fn one_then_list<T>(_: T, _: Vec<T>) {}

    pub fn list_then_borrowed<T>(_: Vec<T>, _: &T) {}

    pub fn borrowed_then_list<T>(_: &T, _: Vec<T>) {}

    pub fn list_then_optional<T>(_: Vec<T>, _: Option<T>) {}

    pub fn optional_then_list<T>(_: Option<T>, _: Vec<T>) {}

    pub fn list_then_other<T, U: PartialOrd>(_: Vec<T>, _: U, _: U) {}

    pub fn other_then_list<T, U: PartialOrd>(_: U, _: U, _: Vec<T>) {}

    pub fn any_or<T>(value: Option<T>, otherwise: T) -> T {
        value.unwrap_or(otherwise)
    }

    pub fn is_there<T>(value: Option<T>) -> bool {
        value.is_some()
    }

    /// For `nil`, nothing says whether it is a number or a text.
    pub fn or_default<T: Default>(value: Option<T>) -> T {
        value.unwrap_or_default()
    }

    /// Only rustc finds out that no text fits, and then `nil` can only be for a number.
    pub fn or_default_of_eight_bytes<T: Default>(value: Option<T>) -> T {
        const { assert!(size_of::<T>() == 8) }
        value.unwrap_or_default()
    }
}

/// A script gets what is inside, or `nil`, or several results.
pub mod parts {
    use std::time::Duration;

    pub fn number() -> Option<u64> {
        None
    }

    pub fn borrowed(text: &str) -> Option<&str> {
        Some(text)
    }

    pub fn fixed() -> Option<&'static str> {
        None
    }

    pub fn held() -> Option<Duration> {
        None
    }

    pub fn list() -> Option<Vec<String>> {
        None
    }

    pub fn either<T>(value: T) -> Option<T> {
        Some(value)
    }

    pub fn two() -> (u32, bool) {
        (0, true)
    }

    pub fn two_kinds(text: &str) -> (Duration, &str) {
        (Duration::ZERO, text)
    }

    type Two = (u8, u8);
    type Four = (Two, Two);
    type Eight = (Four, Four);

    pub fn eight() -> Eight {
        loop {}
    }

    pub fn nine() -> (Eight, Option<u8>) {
        loop {}
    }

    pub fn nine_borrowed() -> &'static (Eight, Option<u8>) {
        loop {}
    }

    type Double<T> = Option<(T, T)>;
    // The number says how often it was doubled, so the last one has more than 2^25 values.
    type Doubled4 = Double<Eight>;
    type Doubled5 = Double<Doubled4>;
    type Doubled6 = Double<Doubled5>;
    type Doubled7 = Double<Doubled6>;
    type Doubled8 = Double<Doubled7>;
    type Doubled9 = Double<Doubled8>;
    type Doubled10 = Double<Doubled9>;
    type Doubled11 = Double<Doubled10>;
    type Doubled12 = Double<Doubled11>;
    type Doubled13 = Double<Doubled12>;
    type Doubled14 = Double<Doubled13>;
    type Doubled15 = Double<Doubled14>;
    type Doubled16 = Double<Doubled15>;
    type Doubled17 = Double<Doubled16>;
    type Doubled18 = Double<Doubled17>;
    type Doubled19 = Double<Doubled18>;
    type Doubled20 = Double<Doubled19>;
    type Doubled21 = Double<Doubled20>;
    type Doubled22 = Double<Doubled21>;
    type Doubled23 = Double<Doubled22>;
    type Doubled24 = Double<Doubled23>;
    type Doubled25 = Double<Doubled24>;

    /// The bindgen has to stop counting early: the whole type is too large to go through, or to print.
    pub fn millions() -> Doubled25 {
        None
    }

    pub fn three() -> ((u32, Duration), Option<&'static str>) {
        ((0, Duration::ZERO), None)
    }

    pub fn two_or_none(text: &str) -> Option<(&str, Option<Duration>)> {
        Some((text, None))
    }

    pub fn or_error() -> Result<Option<(Duration, u32)>, std::fmt::Error> {
        Ok(None)
    }
}

/// Scripts can hold the values of a type without parameters.
pub mod held {
    use std::time::Duration;

    /// In Luau, the table has this name, and the type has the path in front: `held_Basket`.
    pub struct Basket(#[expect(dead_code)] String);

    impl Basket {
        pub fn new(first: &str) -> Self {
            Self(first.to_owned())
        }

        pub fn change(&mut self, _: f64) {}

        pub fn sell(self) -> Result<Coin, super::errors::HTTPParseError> {
            Ok(Coin)
        }

        pub fn pour(&mut self, _: &Self, _: Self) {}

        /// Scripts cannot hold what lives in another value.
        pub fn borrowed(&self) -> &Self {
            self
        }

        pub fn boxed(self: Box<Self>) {}
    }

    #[derive(Clone, Copy)]
    pub struct Coin;

    impl Coin {
        pub fn worth(self) -> u32 {
            0
        }
    }

    /// A tuple variant hides the associated function with its name, and a variant with named fields does not.
    pub enum Hiding {
        Make(u32),
        Give(u32),
        Names { field: u32 },
    }

    #[expect(non_snake_case)]
    impl Hiding {
        /// With the types of the variant, so rustc would take the wrong one.
        pub fn Make(_: u32) -> Self {
            Self::Names { field: 0 }
        }

        /// Its type has no name that a binding could check.
        pub fn Give(_: u32) -> private::Unnamed {
            private::Unnamed
        }

        pub fn Names(_: u32) -> Self {
            Self::Make(0)
        }
    }

    /// The constructor of a tuple variant, such as `Holds`, is a function.
    pub enum Choice {
        Unit,
        Holds(u32),
        Names { field: u32 },
    }

    pub enum WithoutFunctions {
        One,
    }

    pub fn one() -> WithoutFunctions {
        WithoutFunctions::One
    }

    pub fn of_another_crate(of: Duration) -> Duration {
        of
    }

    /// The paths of two types give one name in Luau, so the second one gets a `_` behind it.
    pub mod end {
        pub struct Of;
        pub fn give() -> Of {
            Of
        }
    }
    pub struct end_Of;
    pub fn give() -> end_Of {
        end_Of
    }

    /// The name is that of a type of Luau.
    pub struct number;
    pub fn zero() -> number {
        number
    }

    pub fn chosen(_: impl Into<Coin>) {}

    pub struct Borrows<'a>(pub &'a str);
    pub fn borrows(text: &str) -> Borrows<'_> {
        Borrows(text)
    }

    pub struct WithParameter<T>(pub T);
    pub fn with_a_number() -> WithParameter<u32> {
        WithParameter(0)
    }

    /// No thread but the one of the script has it.
    pub struct OfOneThread(pub std::rc::Rc<()>);
    pub fn of_one_thread() -> OfOneThread {
        OfOneThread(std::rc::Rc::new(()))
    }

    #[doc(hidden)]
    pub mod secret {
        pub struct Unseen;
    }
    pub fn unseen() -> secret::Unseen {
        secret::Unseen
    }

    mod private {
        pub struct Unnamed;
    }
    /// Rust outside of this crate has no name for its type.
    pub fn unnamed() -> private::Unnamed {
        private::Unnamed
    }
}

/// What a script gets when a function fails.
pub mod errors {
    /// The error depends on the type that the caller chooses.
    pub fn one_for_each_type<T: Find>(what: T) -> Result<u32, T::Error> {
        what.find()
    }

    pub trait Find {
        type Error: std::error::Error;
        fn find(self) -> Result<u32, Self::Error>;
    }

    impl Find for f64 {
        type Error = HTTPParseError;
        fn find(self) -> Result<u32, HTTPParseError> {
            Err(HTTPParseError)
        }
    }

    impl Find for &str {
        type Error = KindAsText;
        fn find(self) -> Result<u32, KindAsText> {
            Err(KindAsText)
        }
    }

    pub type Outcome<T = u32, E = HTTPParseError> = Result<T, E>;

    pub fn name_of_the_type(_: &str) -> Result<u32, HTTPParseError> {
        Err(HTTPParseError)
    }

    pub async fn later(_: &str) -> Result<u32, HTTPParseError> {
        Err(HTTPParseError)
    }

    pub fn name_with_a_line() -> Result<(), HTTP_Error> {
        Err(HTTP_Error)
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

    pub fn kind_of_another_crate() -> std::io::Result<()> {
        Ok(())
    }

    /// The type has no name to make a code of.
    pub fn some_error() -> Result<(), impl std::error::Error> {
        Err(HTTPParseError)
    }

    pub fn kind_as_text() -> Result<(), KindAsText> {
        Err(KindAsText)
    }

    pub fn kind_that_changes_it() -> Result<(), KindThatChanges> {
        Err(KindThatChanges)
    }

    pub fn name_without_a_letter() -> Result<(), __> {
        Err(__)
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

    /// Here and below, the code comes from the name of the type. Mostly since a binding cannot call `kind()`.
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

    /// It can call this one, but what it returns has no `Debug`.
    pub fn kind_that_nothing_prints() -> Result<(), KindWithoutDebug> {
        Err(KindWithoutDebug)
    }

    #[derive(Debug)]
    pub struct HTTPParseError;
    implement_error!(HTTPParseError);

    #[derive(Debug)]
    pub struct __;
    implement_error!(__);

    #[derive(Debug)]
    pub struct HTTP_Error;
    implement_error!(HTTP_Error);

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
    use std::{collections::BTreeMap, ops::Mul};

    pub fn both(_: impl ToString) {}

    pub fn one_of_each(_: impl Into<f64>, _: impl AsRef<str>) {}

    pub fn number<T: Into<f64>>(value: T) -> f64 {
        value.into()
    }

    pub fn text<P: AsRef<str>>(_: P) {}

    /// Only `str` fits behind the reference.
    pub fn text_behind_a_reference<T: AsRef<str> + ?Sized>(text: &T) -> usize {
        text.as_ref().len()
    }

    /// `str` does not fit here.
    pub fn behind_a_reference<T: AsRef<str>>(_: &T) {}

    /// The same type each time, and it comes back.
    pub fn twice<T: PartialOrd>(a: T, b: T) -> T {
        if a < b { a } else { b }
    }

    pub fn two<T, U>(_: T, _: U) -> Result<T, super::errors::HTTPParseError> {
        Err(super::errors::HTTPParseError)
    }

    pub struct Holder<T>(T);

    impl<T: Copy> Holder<T> {
        pub fn look_at(_: T) {}
    }

    /// The type of the result does not hold either, but the reason names the bound.
    pub fn none<I: IntoIterator>(of: I) -> I::IntoIter {
        of.into_iter()
    }

    pub trait Maker {
        type Made;
    }
    impl<T, F: Fn() -> T> Maker for F {
        type Made = T;
    }

    /// The reason is that `F` is no `Maker`, wherever the function says it.
    pub fn maker_first<F>(_: F)
    where
        F: Maker,
        <F as Maker>::Made: ToString,
    {
    }
    pub fn maker_last<F>(_: F)
    where
        <F as Maker>::Made: ToString,
        F: Maker,
    {
    }

    pub fn callback(_: impl Fn(u32) -> u32) {}

    pub fn callback_for_any_text<F>(_: F)
    where
        F: for<'x> Fn(&'x str) -> &'x str,
    {
    }

    pub fn as_an_error<T>(value: T) -> Result<(), T> {
        Err(value)
    }

    pub fn in_an_option<T>(value: T) -> Option<(T, [T; 0])> {
        Some((value, []))
    }

    /// Both choices fit. It is the other argument that neither call can have.
    pub fn and_a_text_for_ever<T>(_: T, _: &'static str) {}

    /// What the call passes does not say what `U` is.
    pub fn times<T: Mul<U, Output = T>, U>(_: T) {}

    /// Rust infers `T` from the argument, as in `inferred(1.0)`.
    pub fn inferred<T>(_: <Holder<T> as Contains>::Item) -> f64 {
        0.0
    }
    /// Every type is its own `Out`, but Rust does not infer `T` from that: `not_inferred(1.0)` is an error.
    pub fn not_inferred<T>(_: <T as Same>::Out) -> f64 {
        0.0
    }
    pub trait Contains {
        type Item;
    }
    impl<T> Contains for Holder<T> {
        type Item = T;
    }
    pub trait Same {
        type Out;
    }
    impl<T> Same for T {
        type Out = T;
    }

    /// The last argument tells Rust the type of the first one, also where it is one that we would try.
    pub fn known_later<T: Counted>(_: T::Count, _: T) {}
    pub trait Counted {
        type Count;
    }
    impl Counted for f64 {
        type Count = f64;
    }
    impl Counted for &str {
        type Count = u32;
    }

    /// Here the last argument tells it as the inside of an `Option`.
    pub fn known_later_inside_an_option<U, T: Contains<Item = Option<U>>>(_: U, _: T) {}
    impl Contains for f64 {
        type Item = Option<u8>;
    }
    impl Contains for &str {
        type Item = Option<u16>;
    }

    pub fn names_a_type<T: Default>() -> usize {
        size_of::<T>()
    }

    pub struct OfSize<const N: usize>;

    impl<const N: usize> OfSize<N> {
        pub fn size() -> usize {
            N
        }
    }

    /// The type in the reason is long, but not so long that rustc shortens it.
    pub fn never_holds()
    where
        for<'x> Nested<Nested<Nested<&'x str>>>: Copy,
    {
    }

    type Nested<T> = BTreeMap<String, BTreeMap<String, BTreeMap<String, T>>>;

    /// Two types have a function of this name, but `Two::count` can only be one in Luau. The alias gives one
    /// of them a path of its own.
    pub struct Two<T>(T);
    pub type TwoOfBytes = Two<u8>;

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

/// Types with parameters, for which the script chooses.
pub mod containers {
    use std::{borrow::Borrow, collections::{BTreeMap, BTreeSet}, hash::Hash, marker::PhantomData};

    pub struct Pairs<K, V>(BTreeMap<K, V>);

    impl<K: Ord, V> Pairs<K, V> {
        /// Nothing says what is in it, so the binding has to, and its Luau type has `any` for both.
        pub fn new() -> Self {
            Self(BTreeMap::new())
        }

        /// The order of the parameters makes no difference.
        pub fn from_value(value: V, key: K) -> Self {
            Self(BTreeMap::from([(key, value)]))
        }

        pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
        where
            K: Borrow<Q>,
        {
            self.0.get(key)
        }

        pub fn first(&self) -> Option<(&K, &V)> {
            self.0.first_key_value()
        }

        /// Its own `T` is no parameter of the type, so it is a number or a text.
        pub fn and<T>(&self, other: T) -> T {
            other
        }

        /// NaN is an error here too.
        pub fn put_if_some(&mut self, key: Option<K>, value: V) {
            key.map(|key| self.0.insert(key, value));
        }

        /// A script passes the key itself, or `nil`.
        pub fn get_or_first(&self, key: Option<&K>) -> Option<&V> {
            key.map_or_else(|| self.0.values().next(), |key| self.0.get(key))
        }

        /// It is not compared.
        pub fn has_value(&self, value: Option<&V>) -> bool {
            value.is_some()
        }

    }

    impl<Name: Ord, Count> Pairs<Name, Count> {
        /// In the type, these have the names from there.
        pub fn put(&mut self, name: Name, count: Count) -> Option<Count> {
            self.0.insert(name, count)
        }

        /// Luau refuses a type in itself with others for its parameters.
        pub fn turned(self) -> Pairs<Count, Name> {
            Pairs(BTreeMap::new())
        }
    }

    impl<T: Ord> Pairs<T, T> {
        pub fn swap(&mut self) {}
    }

    impl Pairs<u32, u32> {
        /// Of a map with numbers only, which no script has.
        pub fn sum(&self) -> u32 {
            0
        }
    }

    /// What compares or hashes takes no NaN, however the condition says it.
    pub struct Bag<T>(Vec<T>);

    impl<T> Bag<T> {
        /// The order is that of the references.
        pub fn is_first(&self, one: &T) -> bool
        where
            for<'a> &'a T: Ord,
        {
            self.0.iter().all(|other| one <= other)
        }

        /// The order is that of the `Option`.
        pub fn is_before(&self, one: Option<T>, other: Option<T>) -> bool
        where
            Option<T>: Ord,
        {
            one < other
        }

        /// `PartialOrd` has a type on both sides.
        pub fn is_below<U>(&self, one: T, all: &Bag<U>) -> bool
        where
            U: PartialOrd<T>,
        {
            all.0.iter().any(|other| *other > one)
        }

        /// The trait demands an order.
        pub fn is_named(&self, _: T) -> bool
        where
            T: Name,
        {
            true
        }

        pub fn hash(&self, _: T)
        where
            (T, u32): Hash,
        {
        }

        /// It is `T`, which nothing orders.
        pub fn keep<K: Ord>(&self, _: BTreeSet<K>, _: <Two<K, T> as Second>::Out) {}

        /// NaN is equal to itself here.
        pub fn has(&self, one: &T) -> bool
        where
            T: PartialEq,
        {
            self.0.contains(one)
        }
    }

    pub trait Name: Ord {}
    impl<T: Ord> Name for T {}

    /// Only its keys are in an order, and both conditions say so in terms of another type.
    pub struct Index<K, V>(BTreeMap<K, V>);
    pub trait Parts {
        type Key: Ord;
        type Value;
    }
    impl<K: Ord, V> Parts for Index<K, V> {
        type Key = K;
        type Value = V;
    }

    impl<K, V> Index<K, V>
    where
        Self: Parts<Key = K, Value = V>,
        <Self as Parts>::Key: Ord,
    {
        pub fn has(&self, key: &<Self as Parts>::Key) -> bool {
            self.0.contains_key(key)
        }

        pub fn put(&mut self, key: K, value: <Self as Parts>::Value) {
            self.0.insert(key, value);
        }
    }

    /// The default has another parameter in it, so a script passes a number or `nil` as the second argument.
    pub struct Pick<T, S = Option<T>>(T, S);
    impl<T, S> Pick<T, S> {
        pub fn new(value: T, other: S) -> Self {
            Self(value, other)
        }
    }

    pub struct Two<A, B>(A, B);
    pub trait Second {
        type Out;
    }
    impl<A, B> Second for Two<A, B> {
        type Out = B;
    }

    pub trait Meta {
        type Output;
    }
    impl<T> Meta for T {
        type Output = u8;
    }

    /// The default is only a `u8` once rustc has looked up what it stands for.
    pub struct WithMeta<T, M = <T as Meta>::Output>(T, PhantomData<M>);

    impl<T> WithMeta<T, u8> {
        pub fn new(value: T) -> Self {
            Self(value, PhantomData)
        }
    }

    impl<'a, T, M> IntoIterator for &'a WithMeta<T, M> {
        type Item = &'a T;
        type IntoIter = std::option::IntoIter<&'a T>;
        fn into_iter(self) -> Self::IntoIter {
            Some(&self.0).into_iter()
        }
    }

    /// The text in the default lives for ever, and the reference to the value for the call.
    pub struct WithText<T, S = &'static str>(T, PhantomData<S>);

    impl<T> WithText<T> {
        pub fn new(value: T) -> Self {
            Self(value, PhantomData)
        }

        pub fn get(&self) -> &T {
            &self.0
        }
    }

    /// The bindings have the default.
    pub struct WithDefault<T, S = u8>(T, PhantomData<S>);

    impl<T> WithDefault<T> {
        pub fn new(value: T) -> Self {
            Self(value, PhantomData)
        }

        pub fn into_inner(self) -> T {
            self.0
        }
    }

    /// No argument says what `S` is, so the binding has to name the type with its default.
    pub struct OnlyDefault<S = u8>(PhantomData<S>);

    impl<S> OnlyDefault<S> {
        pub fn new() -> Self {
            Self(PhantomData)
        }
    }

    /// Scripts cannot hold it: `Item`, which stands for `T`, can be a text, and so is not `Copy`.
    pub struct Copied<T: Copy>(T);

    impl<T: Copy> Copied<T> {
        pub fn new(value: T) -> Self {
            Self(value)
        }
    }

    /// It does nothing with the value but take it, so that can be anything.
    pub fn close<T>(_: T) {}

    /// It could do something with it, so that is a number or a text.
    pub fn close_a_copy<T: Clone>(_: T) {}

    /// Luau has no name for the type parameter of the container, but it is the same one for the key.
    pub fn is_in<Q: Ord + ?Sized>(all: &BTreeSet<impl Borrow<Q> + Ord>, key: &Q) -> bool {
        all.contains(key)
    }

    /// Scripts have no functions of it here, because this crate does not pass it on.
    pub fn list<T>(first: T) -> Vec<T> {
        vec![first]
    }

    /// What it gives is a `Vec` that the script holds, so it takes one too, and no table.
    pub fn turned<T>(list: Vec<T>) -> Vec<T> {
        list
    }

    pub fn change_list<T: Ord>(_: &mut Vec<T>, _: BTreeSet<T>) {}

    mod hidden {
        pub struct Clock<S = u8>(std::marker::PhantomData<S>);
        impl<S> Clock<S> {
            pub fn new() -> Self {
                Self(std::marker::PhantomData)
            }
        }

        pub struct Wrapper<T>(pub T);
    }

    /// The only name of the type, for what its parameter is by default. That is not enough yet.
    pub type Clock = hidden::Clock;

    /// Nobody can name the type and say what is in it.
    pub fn wrap<T>(one: T) -> hidden::Wrapper<T> {
        hidden::Wrapper(one)
    }
}

/// Luau's old checker refuses types that lead back to each other with other parameters.
pub mod circles {
    use std::slice;

    pub struct Chain<T>(Vec<T>);
    impl<T> Chain<T> {
        pub fn new() -> Self {
            Self(Vec::new())
        }

        pub fn add(&mut self, one: T) {
            self.0.push(one);
        }

        pub fn count(&self) -> Count {
            Count
        }

        pub fn total(&self) -> Amount {
            Amount
        }

        pub fn queue(self) -> Queue<T> {
            Queue(self.0)
        }
    }

    /// Its name comes behind that of the chain, and that of `Amount` before it.
    pub struct Count;
    impl Count {
        pub fn chain<T>(&self, one: T) -> Chain<T> {
            Chain(vec![one])
        }
    }

    pub struct Amount;
    impl Amount {
        pub fn chain<T>(&self, one: T) -> Chain<T> {
            Chain(vec![one])
        }
    }

    /// Its methods lead nowhere, so all others know what is in it. The parameter has another name than theirs.
    pub struct Queue<Item>(Vec<Item>);
    impl<Item> Queue<Item> {
        /// This is no method, so it leads nowhere either.
        pub fn of(chain: Chain<Item>) -> Self {
            Self(chain.0)
        }

        pub fn next(&mut self) -> Option<Item> {
            self.0.pop()
        }
    }

    /// The default is what the loop gives, and Luau does not know its name.
    pub struct Rows<T, S = T>(Vec<S>, Option<T>);
    impl<T> Rows<T> {
        pub fn new() -> Self {
            Self(Vec::new(), None)
        }
    }
    impl<'a, T, S> IntoIterator for &'a Rows<T, S> {
        type Item = &'a S;
        type IntoIter = slice::Iter<'a, S>;
        fn into_iter(self) -> Self::IntoIter {
            self.0.iter()
        }
    }
}

/// Types that Rust can loop over a reference to.
pub mod loops {
    use std::{array, fmt, option, slice};

    /// The functions that give them, and nothing else, so scripts can hold them.
    pub fn all() -> ((Names, Prices), ((Gaps, Lines), Moves)) {
        loop {}
    }

    pub struct Names(Vec<String>);

    /// A script cannot tell a copy of a text from the text.
    impl<'a> IntoIterator for &'a Names {
        type Item = &'a String;
        type IntoIter = slice::Iter<'a, String>;
        fn into_iter(self) -> Self::IntoIter {
            self.0.iter()
        }
    }

    pub struct Prices([(Fruit, Option<u32>); 1]);

    /// Only the first result must not be `nil`.
    impl IntoIterator for &Prices {
        type Item = (Fruit, Option<u32>);
        type IntoIter = array::IntoIter<Self::Item, 1>;
        fn into_iter(self) -> Self::IntoIter {
            self.0.into_iter()
        }
    }

    /// Scripts only get one from the loop above.
    #[derive(Clone, Copy)]
    pub struct Fruit(u8);

    impl<'a> IntoIterator for &'a Fruit {
        type Item = &'a u8;
        type IntoIter = option::IntoIter<&'a u8>;
        fn into_iter(self) -> Self::IntoIter {
            Some(&self.0).into_iter()
        }
    }

    pub struct Gaps(Vec<Option<u32>>);

    impl<'a> IntoIterator for &'a Gaps {
        type Item = &'a Option<u32>;
        type IntoIter = slice::Iter<'a, Option<u32>>;
        fn into_iter(self) -> Self::IntoIter {
            self.0.iter()
        }
    }

    pub struct Lines;

    impl IntoIterator for &Lines {
        type Item = Result<String, fmt::Error>;
        type IntoIter = option::IntoIter<Self::Item>;
        fn into_iter(self) -> Self::IntoIter {
            None.into_iter()
        }
    }

    pub struct Moves(Vec<((u32, Option<(f64, f64)>), bool)>);

    /// Without the inner pair, the boolean would be in the place of its first part.
    impl<'a> IntoIterator for &'a Moves {
        type Item = (&'a (u32, Option<(f64, f64)>), &'a bool);
        type IntoIter = option::IntoIter<Self::Item>;
        fn into_iter(self) -> Self::IntoIter {
            self.0.first().map(|(from, to)| (from, to)).into_iter()
        }
    }

    /// No function gives one.
    pub struct Unseen;

    impl IntoIterator for &Unseen {
        type Item = u8;
        type IntoIter = option::IntoIter<u8>;
        fn into_iter(self) -> Self::IntoIter {
            None.into_iter()
        }
    }
}

/// What a script passes lives for the call.
pub mod kept {
    use std::fmt::Display;

    pub trait Rare {}
    impl Rare for &'static str {}

    pub fn text(_: &'static str) {}

    /// A number has no lifetime.
    pub fn value(_: impl Display + 'static) {}

    pub struct Borrows<'a>(&'a str);

    impl<'a> Borrows<'a>
    where
        &'a u8: Rare,
    {
        pub fn needs_a_rare_number() {}
    }
    impl<'a> Borrows<'a>
    where
        for<'x> &'x str: Rare,
    {
        pub fn needs_every_text() {}
    }
}

/// These need unsafe code, a special processor, or a value that nobody has.
pub mod never {
    /// # Safety
    /// None.
    pub unsafe fn unsafe_function() {}

    /// Not every processor has these features. rustc knows both on x86_64 and on aarch64, and neoc is only
    /// built for these two.
    #[target_feature(enable = "aes")]
    #[target_feature(enable = "sm4")]
    pub fn special_processor() {}

    /// Every processor has these, but rustc does not take that into account.
    #[cfg_attr(target_arch = "x86_64", target_feature(enable = "sse2"))]
    #[cfg_attr(target_arch = "aarch64", target_feature(enable = "neon"))]
    pub fn every_processor() {}

    pub fn pointer(_: *const u8) {}

    pub fn no_value(_: !) {}

    pub static mut CHANGES: u32 = 0;

    unsafe extern "C" {
        pub static UNKNOWN: u32;
        pub safe fn any_number_of_arguments(_: i32, ...);
    }
}

/// The bindgen has no way yet to offer these.
pub mod not_yet {
    use std::path::{Path, PathBuf};

    pub fn numbers(_: Vec<u32>) {}

    pub fn any_value_as_result<T: std::str::FromStr>(text: &str) -> Option<T> {
        text.parse().ok()
    }

    /// Unlike for `&T`, a text does not fit.
    pub fn any_value_to_change<T>(_: &mut T) {}

    pub fn associated<I: Iterator>(_: Vec<I::Item>, _: &I) {}

    pub fn associated_error<T: std::str::FromStr>(_: &str) -> Result<(), T::Err>
    where
        T::Err: std::error::Error,
    {
        Ok(())
    }

    pub fn trait_object(_: &dyn ToString) {}

    pub fn implementor() -> impl Copy {}

    pub fn callback_object(_: &mut dyn FnMut(u32)) {}

    pub fn callback_pointer(_: fn()) {}

    pub fn changes_a_number(_: &mut u32) {}

    pub fn changes_a_text(_: &mut str) {}

    pub fn borrows_a_text_twice(_: &&str) {}

    pub fn borrows_an_owned_text(_: &String) {}

    pub fn slice(_: &[u32]) {}

    pub fn array(_: [u8; 4]) {}

    pub fn three() -> (u32, u32, u32) {
        (0, 0, 0)
    }

    /// For `None`, a script would get the number in the second place.
    pub fn maybe_two_and_one() -> (Option<(u32, bool)>, u32) {
        (None, 5)
    }

    pub fn one_maybe_two_and_one() -> ((u32, Option<(u32, bool)>), u32) {
        ((1, None), 5)
    }

    /// In a script, two of the values would be `nil`.
    pub fn maybe_maybe() -> Option<Option<u32>> {
        None
    }

    pub fn maybe_nothing() -> Option<()> {
        None
    }

    pub fn optional_held(_: Option<std::time::Duration>) {}

    pub fn optional_borrowed(_: Option<&std::time::Duration>) {}

    /// A script has one `nil` for both.
    pub fn optional_twice(_: Option<Option<u32>>) {}

    pub fn nested(_: Result<u32, u32>) {}

    pub fn character(_: char) {}

    pub fn owned(_: String) {}

    pub fn paths(_: &Path) -> PathBuf {
        PathBuf::new()
    }

    pub fn small(_: f32) {}

    pub fn wide(_: u128) {}

    pub fn nothing_as_error() -> Result<u32, ()> {
        Ok(0)
    }

    pub fn object_as_error() -> Result<(), Object> {
        Ok(())
    }

    pub fn any_error() -> Result<(), Box<dyn std::error::Error>> {
        Ok(())
    }

    struct Hidden;

    /// No path leads to the type.
    pub fn private_type(_: Hidden) {}

    pub async fn later_with<T: ToString>(value: T) -> String {
        value.to_string()
    }

    pub async fn later_object() -> Object {
        std::future::pending().await
    }

    #[rustfmt::skip]
    pub fn many(_: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8) {}

    pub const CONSTANT: u32 = 0;
    pub static STATIC: u32 = 0;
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
        /// Nobody can compute it, and nobody has to.
        pub const FOR_16_BITS: () = assert!(size_of::<usize>() == 2);
    }

    pub union Overlap {
        pub whole: u32,
    }
}
