@module-bindgen
Feature: See what scripts get of a crate
  As a Rust developer
  I want a report of what scripts get of a crate, and why not the rest
  So that I know what to change in the crate, and what to wait for

  Rule: Every public item has an answer

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn shout(text: &str) -> String { text.to_uppercase() }
        pub unsafe fn peek(_address: usize) -> u8 { 0 }
        pub fn initial() -> char { 's' }
        pub fn price(_name: &str) -> Result<u32, UnknownName> { Err(UnknownName) }
        #[derive(Debug)]
        pub struct UnknownName;
        impl std::error::Error for UnknownName {}
        impl std::fmt::Display for UnknownName {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("unknown") }
        }
        pub fn order(_name: &str) -> Result<u32, SoldOut> { Err(SoldOut { since: 3 }) }
        pub struct SoldOut { pub since: u32 }
        impl SoldOut { pub fn limit() -> u32 { 3 } }
        pub fn end() {}
        #[doc(hidden)]
        pub fn for_macros() {}
        """
      When I ask for the report of `shop`

    Scenario: The report lists what the compiled crate has
      Then the report lists only:
        """
        - crate `shop`: a table
        - struct `shop::SoldOut`: a table
        - associated function `shop::SoldOut::limit`: offered as `() -> u32`
        - field `shop::SoldOut::since`: not available: scripts only get functions
        - struct `shop::UnknownName`: a table
        - function `shop::end`: offered as `() -> ()`, which a script writes as `["end"]`
        - function `shop::initial`: not available: it gives `char`
        - function `shop::order`: not available: it fails with `SoldOut`, which is no `Error`
        - function `shop::peek`: not available: it is unsafe
        - function `shop::price`: offered as `(&str) -> u32, or the error 'unknown_name'`
        - function `shop::shout`: offered as `(&str) -> String`
        """

    Scenario: The report says how much there is of each kind
      Then the report has the line "| all | 7 | 4 |"
      And the report has the line "| function | 3 | 3 |"
      And the report has the line "| struct | 2 | 0 |"

  Rule: rustc says what is offered

    Scenario: A script's text lives for the call, so a function that keeps it is not offered
      Given a Rust crate `names` containing:
        """
        pub fn keep_for_ever(_name: &'static str) {}
        pub fn keep(value: impl ToString + 'static) -> String { value.to_string() }
        """
      When I ask for the report of `names`
      Then the report lists only:
        """
        - crate `names`: a table
        - function `names::keep`: offered as `(f64) -> String`
        - function `names::keep_for_ever`: not available: a call does not meet its conditions for lifetimes
        """

    Scenario: Where Rust lets the caller choose a type, a script has numbers and texts
      Given a Rust crate `labels` containing:
        """
        pub fn label(value: impl ToString) -> String { value.to_string() }
        pub fn half(value: impl Into<f64>) -> f64 { value.into() / 2.0 }
        pub fn length<T: AsRef<str> + ?Sized>(text: &T) -> usize { text.as_ref().len() }
        pub fn longest(names: impl Iterator<Item = String>) -> usize { names.map(|name| name.len()).max().unwrap_or(0) }
        """
      When I ask for the report of `labels`
      Then the report lists only:
        """
        - crate `labels`: a table
        - function `labels::half`: offered as `(f64) -> f64`
        - function `labels::label`: offered as `(f64) -> String` or `(&str) -> String`
        - function `labels::length`: offered as `(&str) -> usize`
        - function `labels::longest`: not available: none of these holds: `f64: Iterator`, `&str: Iterator`
        """

    Scenario: What a crate checks while it is built is checked before the report
      Given a Rust crate `packing` containing:
        """
        pub fn pack<T: ToString>(_value: T) { const { assert!(size_of::<Option<T>>() > size_of::<T>(), "no references") } }
        """
      When I ask for the report of `packing`
      Then the report lists only:
        """
        - crate `packing`: a table
        - function `packing::pack`: offered as `(f64) -> ()`
        """

    Scenario: A call that rustc knows to be a mistake is not offered
      Given a Rust crate `shop` containing:
        """
        pub use std::mem::discriminant as kind;
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - function `shop::kind`: not available: rustc refuses it: the return value of `mem::discriminant` is unspecified when called with a non-enum type
        """

    Scenario: A bound without an end does not stop the report
      Given a Rust crate `mirrors` containing:
        """
        pub struct Mirror<T>(T);
        pub trait Reflects { type Image; }
        impl Reflects for f64 { type Image = Mirror<f64>; }
        impl<T> Reflects for Mirror<T> { type Image = Mirror<Mirror<T>>; }
        pub trait Endless {}
        impl<T: Reflects<Image: Endless>> Endless for T {}
        pub fn look(_into: impl Endless) {}
        pub fn count() -> u32 { 2 }
        """
      When I ask for the report of `mirrors`
      Then the report has the line "- function `mirrors::count`: offered as `() -> u32`"
      And the report has the line "- function `mirrors::look`: not available: rustc gives up on its bounds"

  Rule: Scripts can hold the values of a struct, enum or union

    Scenario: A function can give one, change it, look at it, and take it
      Given a Rust crate `shop` containing:
        """
        pub struct Basket(Vec<String>);
        impl Basket {
            pub fn new() -> Basket { Basket(Vec::new()) }
            pub fn put(&mut self, fruit: &str) { self.0.push(fruit.to_owned()) }
            pub fn count(&self) -> usize { self.0.len() }
            pub fn sell(self) -> u32 { 5 }
        }
        pub fn sleep(_: &std::time::Duration) {}
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - struct `shop::Basket`: a table
        - method `shop::Basket::count`: offered as `(&Basket) -> usize`
        - associated function `shop::Basket::new`: offered as `() -> Basket`
        - method `shop::Basket::put`: offered as `(&mut Basket, &str) -> ()`
        - method `shop::Basket::sell`: offered as `(Basket) -> u32`
        - function `shop::sleep`: offered as `(&Duration) -> ()`
        """

    Scenario: A script can hold a value of a dependency that the crate does not re-export
      Given a Rust crate `prices`, which `shop` calls `inner`, containing:
        """
        pub struct Price(pub u32);
        """
      And a Rust crate `shop` containing:
        """
        pub fn price() -> inner::Price { inner::Price(3) }
        pub fn show(price: &inner::Price) -> u32 { price.0 }
        pub fn pay(price: inner::Price) -> u32 { price.0 }
        /// With a parameter, so it is no public name for `Price`.
        pub type Priced<const N: usize> = inner::Price;
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - type alias `shop::Priced`: not available: scripts only get functions
        - function `shop::pay`: offered as `(prices::Price) -> u32`
        - function `shop::price`: offered as `() -> prices::Price`
        - function `shop::show`: offered as `(&prices::Price) -> u32`
        """

    Scenario: A script gets the way to reserve memory that can fail, and not the one that aborts
      Given a Rust crate `shop` containing:
        """
        pub struct Basket(Vec<u8>);
        impl Basket {
            pub fn with_capacity(most: usize) -> Self { Self(Vec::with_capacity(most)) }
            pub fn reserve(&mut self, more: usize) { self.0.reserve(more) }
            pub fn try_reserve(&mut self, more: usize) -> Result<(), std::collections::TryReserveError> {
                self.0.try_reserve(more)
            }
        }
        pub struct Till;
        impl Till {
            pub fn reserve(&self, _: u32) {}
            pub fn try_reserve(&self, _: u32) -> bool { false }
        }
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - struct `shop::Basket`: a table
        - method `shop::Basket::reserve`: not available: it aborts the program if there is too little memory, and `try_reserve` fails instead
        - method `shop::Basket::try_reserve`: offered as `(&mut Basket, usize) -> (), or the error 'try_reserve_error'`
        - associated function `shop::Basket::with_capacity`: not available: it aborts the program if there is too little memory, and `try_reserve` fails instead
        - struct `shop::Till`: a table
        - method `shop::Till::reserve`: offered as `(&Till, u32) -> ()`
        - method `shop::Till::try_reserve`: offered as `(&Till, u32) -> bool`
        """

    Scenario: A way to reserve memory stays if it can fail itself, or if scripts have no other that can
      Given a Rust crate `shop` containing:
        """
        pub struct Crate(Vec<u8>);
        impl Crate {
            pub fn with_capacity(most: usize) -> Result<Self, std::collections::TryReserveError> {
                let mut all = Vec::new();
                all.try_reserve(most)?;
                Ok(Self(all))
            }
            pub fn try_reserve(&mut self, more: usize) -> Result<(), std::collections::TryReserveError> {
                self.0.try_reserve(more)
            }
        }
        pub struct Shelf;
        impl Shelf {
            #[allow(non_upper_case_globals)]
            pub const try_reserve: u32 = 3;
            pub fn reserve(&self, _: u32) {}
        }
        pub struct Tray(Vec<u8>);
        impl Tray {
            pub fn reserve(&mut self, more: usize) { self.try_reserve(more).unwrap() }
            fn try_reserve(&mut self, more: usize) -> Result<(), std::collections::TryReserveError> {
                self.0.try_reserve(more)
            }
        }
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - struct `shop::Crate`: a table
        - method `shop::Crate::try_reserve`: offered as `(&mut Crate, usize) -> (), or the error 'try_reserve_error'`
        - associated function `shop::Crate::with_capacity`: offered as `(usize) -> Crate, or the error 'try_reserve_error'`
        - struct `shop::Shelf`: a table
        - method `shop::Shelf::reserve`: offered as `(&Shelf, u32) -> ()`
        - associated constant `shop::Shelf::try_reserve`: not available: scripts only get functions
        - struct `shop::Tray`: a table
        - method `shop::Tray::reserve`: offered as `(&mut Tray, usize) -> ()`
        """

    Scenario: For a type that the caller could choose, a value holds whatever the script puts in
      Given a Rust crate `shop` containing:
        """
        use std::{borrow::Borrow, collections::BTreeMap, hash::RandomState};
        pub struct Stock<K, V>(BTreeMap<K, V>);
        impl<K, V> Stock<K, V> {
            pub fn new() -> Self { Self(BTreeMap::new()) }
            pub fn put(&mut self, name: K, count: V) -> Option<V> where K: Ord { self.0.insert(name, count) }
            pub fn count<Q: Ord + ?Sized>(&self, name: &Q) -> Option<&V> where K: Borrow<Q> + Ord { self.0.get(name) }
            pub fn change(&mut self) -> Option<&mut V> { self.0.values_mut().next() }
            pub fn first(&self) -> Option<(&K, &V)> { self.0.iter().next() }
            pub fn sum(&self) -> u32 where V: Into<u32> + Copy { 0 }
        }
        pub struct Names<T, S = RandomState>(Vec<T>, S);
        impl<T, S> Names<T, S> { pub fn all(self) -> Vec<T> { self.0 } }
        pub fn drop<T>(_: T) {}
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - struct `shop::Names`: a table
        - method `shop::Names::all`: offered as `(Names<T>) -> Vec<T>`
        - struct `shop::Stock`: a table
        - method `shop::Stock::change`: not available: it gives `Option<&mut V>`
        - method `shop::Stock::count`: offered as `(&Stock<K, V>, &Q) -> Option<&V>`
        - method `shop::Stock::first`: offered as `(&Stock<K, V>) -> Option<(&K, &V)>`
        - associated function `shop::Stock::new`: offered as `() -> Stock<K, V>`
        - method `shop::Stock::put`: offered as `(&mut Stock<K, V>, K, V) -> Option<V>`
        - method `shop::Stock::sum`: not available: `Item: Copy` does not hold
        - function `shop::drop`: offered as `(T) -> ()`
        """

    Scenario: A borrowed result, or a value of a type with other parameters, is not available
      Given a Rust crate `shop` containing:
        """
        pub struct Fruit;
        pub struct Basket(Fruit);
        impl Basket { pub fn first(&self) -> &Fruit { &self.0 } }
        pub struct Label<T>(T);
        pub fn label() -> Label<u32> { Label(3) }
        pub struct View<'a>(&'a str);
        pub fn view(_: &View) {}
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - struct `shop::Basket`: a table
        - method `shop::Basket::first`: not available: it gives `&Fruit`
        - struct `shop::Fruit`: a table
        - struct `shop::Label`: a table
        - struct `shop::View`: a table
        - function `shop::label`: not available: it gives `Label<u32>`
        - function `shop::view`: not available: it takes `&View<'_>`
        """

  Rule: Scripts use the names of the crate

    Scenario: A hidden function is not offered under the name of a public one
      Given a Rust crate `shop` containing:
        """
        pub mod prices { pub fn price() -> u32 { 2 } }
        pub use prices::*;
        #[doc(hidden)]
        pub fn price() -> u32 { 1 }
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - module `shop::prices`: a table
        - function `shop::prices::price`: offered as `() -> u32`
        """

    Scenario: A type that only an alias leads to is listed with what is inside
      Given a Rust crate `clocks` containing:
        """
        mod private {
            pub struct Clock;
            impl Clock { pub fn now() -> u64 { 0 } }
        }
        pub type Clock = private::Clock;
        """
      When I ask for the report of `clocks`
      Then the report lists only:
        """
        - crate `clocks`: a table
        - type alias `clocks::Clock`: a table
        - associated function `clocks::Clock::now`: offered as `() -> u64`
        """

    Scenario: What is inside a module is listed once, under the module's shortest path
      Given a Rust crate `house` containing:
        """
        pub mod kitchen { pub fn cook() {} }
        pub mod tour { pub use crate::kitchen as first_room; }
        """
      When I ask for the report of `house`
      Then the report lists only:
        """
        - crate `house`: a table
        - module `house::kitchen`: a table
        - function `house::kitchen::cook`: offered as `() -> ()`
        - module `house::tour`: a table
        """

    Scenario: A crate can offer itself
      Given a Rust crate `mirror` containing:
        """
        pub extern crate self as image;
        pub fn wipe() {}
        """
      When I ask for the report of `mirror`
      Then the report lists only:
        """
        - crate `mirror`: a table
        - function `mirror::wipe`: offered as `() -> ()`
        """

    Scenario: A crate can offer two versions of another one, under names of its own
      Given a Rust crate `prices`, which `shop` calls `old`, containing:
        """
        pub fn price() -> u32 { 1 }
        """
      And a Rust crate `prices`, which `shop` calls `new`, containing:
        """
        pub fn price() -> i64 { 1 }
        """
      And a Rust crate `shop` containing:
        """
        pub use old as before;
        pub use new::price;
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - crate `shop::before`: a table
        - function `shop::before::price`: offered as `() -> u32`
        - function `shop::price`: offered as `() -> i64`
        """

    Scenario: What a crate offers with `extern crate` is not available, because it can be hidden
      Given a Rust crate `prices` containing:
        """
        pub fn price() -> u32 { 1 }
        """
      And a Rust crate `shop` containing:
        """
        #[doc(hidden)]
        pub extern crate prices as inner;
        pub use inner as shown;

        pub extern crate alloc;
        """
      When I ask for the report of `shop`
      Then the report lists only:
        """
        - crate `shop`: a table
        - crate `shop::alloc`: not available: a compiled crate does not say whether its `extern crate` is hidden
        - crate `shop::shown`: a table
        - function `shop::shown::price`: offered as `() -> u32`
        """

    Scenario: A function that shares one of its paths with a module is offered under the other one
      Given a Rust crate `drawing` containing:
        """
        pub mod shapes { pub fn area(side: f64) -> f64 { side * side } }
        pub use shapes::area;
        pub mod area {}
        pub mod color {}
        pub fn color() {}
        """
      When I ask for the report of `drawing`
      Then the report lists only:
        """
        - crate `drawing`: a table
        - module `drawing::area`: a table
        - module `drawing::color`: a table
        - function `drawing::color`: not available: a module or a type has the same path
        - module `drawing::shapes`: a table
        - function `drawing::shapes::area`: offered as `(f64) -> f64`
        """

    Scenario: Different items with the same path have a line each
      Given a Rust crate `shelf` containing:
        """
        pub struct Box<T>(T);
        impl Box<u32> { pub fn size() -> u32 { 4 } }
        impl Box<f64> { pub fn size() -> u32 { 8 } }
        """
      When I ask for the report of `shelf`
      Then the report lists only:
        """
        - crate `shelf`: a table
        - struct `shelf::Box`: a table
        - associated function `shelf::Box::size`: not available: rustc refuses it: multiple applicable items in scope
        - associated function `shelf::Box::size`: not available: rustc refuses it: multiple applicable items in scope
        """

    Scenario: What a crate adds to a type that it has no name for is listed too
      Given a Rust crate `shapes` containing:
        """
        pub trait Shape {}
        impl dyn Shape { pub fn unit() -> f64 { 1.0 } }
        """
      When I ask for the report of `shapes`
      Then the report lists only:
        """
        - associated function `<dyn shapes::Shape>::unit`: not available: the crate has no name for the type that it is in
        - crate `shapes`: a table
        - trait `shapes::Shape`: not available: scripts only get functions
        """

    Scenario: What `alloc` adds to a type is not listed for a crate that only uses `core`
      Given a Rust crate `words` containing:
        """
        #![no_std]
        pub use core::primitive::str as text;
        """
      When I ask for the report of `words`
      Then the report has the line "- method `words::text::is_empty`: offered as `(&str) -> bool`"
      But the report does not mention "words::text::to_uppercase"

    Scenario: A crate can have a keyword of Rust as its name, and an old one can have them inside
      Given a Rust crate `gen` of edition 2015 containing:
        """
        pub fn async() -> u32 { 4 }
        """
      When I ask for the report of `gen`
      Then the report lists only:
        """
        - crate `gen`: a table
        - function `gen::async`: offered as `() -> u32`
        """

    Scenario: A crate can have the name of one of Rust's modules
      Given a Rust crate `fmt` containing:
        """
        pub fn width() -> u32 { 4 }
        """
      When I ask for the report of `fmt`
      Then the report has the line "- function `fmt::width`: offered as `() -> u32`"

    Scenario Outline: A crate can have a name that is also in the source around its bindings
      Given a Rust crate `<name>` containing:
        """
        pub fn check(_: &str) -> std::fmt::Result { Ok(()) }
        """
      When I ask for the report of `<name>`
      Then the report has the line "- function `<name>::check`: offered as `(&str) -> (), or the error 'error'`"

      Examples:
        | name    |
        | String  |
        | Coded   |
        | vm      |
        | offer_0 |

    Scenario: A crate can have its own name for a type of Rust
      Given a Rust crate `shop` containing:
        """
        #[doc(hidden)]
        pub use std::string::String as Label;
        pub fn double(text: impl ToString) -> Label { text.to_string().repeat(2) }
        """
      When I ask for the report of `shop`
      Then the report has the line "- function `shop::double`: offered as `(f64) -> Label` or `(&str) -> Label`"

    Scenario: A binding calls Rust's own function, and not that of a crate called `str`
      Given a Rust crate `str` containing:
        """
        pub fn number(text: &str) -> Result<&str, std::num::ParseFloatError> { text.parse::<f64>().map(|_| text) }
        /// Rust has one for texts. This one takes none.
        pub fn to_owned(_: u32) {}
        """
      When I ask for the report of `str`
      Then the report has the line "- function `str::number`: offered as `(&str) -> &str, or the error 'parse_float_error'`"

  Rule: There is no report of what the bindgen cannot work with

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn shout(text: &str) -> String { text.to_uppercase() }
        """

    Scenario: Without the compiled crate there is no report
      Given the compiled `shop` is lost
      When I ask for the report of `shop`
      Then it fails with "can't find crate for `shop`"

    Scenario: What `cargo check` writes is not enough
      Given `shop` is only checked, and not built
      When I ask for the report of `shop`
      Then it fails with "of the crate `shop`, rustc only finds the metadata that `cargo check` writes"

    Scenario: Without `luau-vm` nobody can say what scripts can call
      When I ask for the report of `shop` without `luau-vm`
      Then it fails with "can't find crate for `luau_vm`"

    Scenario: A name that no crate can have is refused
      When I ask for the report of `shop.rs`
      Then it fails with "`shop.rs` cannot be the name of a crate"

    Scenario: rustc says which argument it does not know
      When I ask for the report of `shop` with the argument `--no-such-thing`
      Then it fails with "no-such-thing"

  Rule: In a package that uses the crate and `luau-vm`, the name of the crate is enough

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn price() -> u32 { 4 }
        """

    Scenario: The program finds the crate and rustc's libraries
      Given a package that uses `shop` and `luau-vm`
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: The package has another name for the crate
      Given a package that uses `shop` as `my-store`, and `luau-vm`
      When I run `module-bindgen my-store` in this folder
      Then the report has the line "- function `my_store::price`: offered as `() -> u32`"

    Scenario: A crate is not there if only another package turns it on
      Given a package that uses `shop` and `luau-vm`
      But only another package of the workspace turns `shop` on
      When I run `module-bindgen shop` in this folder
      Then it fails with "can't find crate for `shop`"

    Scenario: A crate is not there if only an unstable cargo turns it on
      Given a package that uses `shop` and `luau-vm`
      But only another package of the workspace turns `shop` on
      And its settings let an unstable cargo turn on what any package of the workspace does
      When I run `module-bindgen shop` in this folder
      Then it fails with "can't find crate for `shop`"

    Scenario: A crate is not there if only an unstable Rust has a use for it
      Given a package that uses `shop` and `luau-vm`
      But the package only uses `shop` where an unstable `cfg` holds
      When I run `module-bindgen shop` in this folder
      Then it fails with "can't find crate for `shop`"

    Scenario: A crate that is off is not there, even if the package uses another one with its name and version
      Given a package that uses `shop` and `luau-vm`
      But only another package of the workspace turns `shop` on
      And the package uses another `shop` of the same version as `fork`
      When I run `module-bindgen shop` in this folder
      Then it fails with "can't find crate for `shop`"

    Scenario: The report is about the version that the package gets, even if an unstable cargo would take another
      Given a package that uses `shop` and `luau-vm`
      But there are two versions of `shop`, and only the newer one has `price`
      And its settings let an unstable cargo take the older one
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: What only other packages of the workspace need does not have to be there
      Given a package that uses `shop` and `luau-vm`
      But besides `shop`, its workspace uses a crate that is not on this PC
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario Outline: The package can call a crate as one of Rust's own is called
      Given a package that uses `shop` as `<name>`, and `luau-vm`
      When I run `module-bindgen <name>` in this folder
      Then the report has the line "- function `<name>::price`: offered as `() -> u32`"

      Examples:
        | name  |
        | core  |
        | alloc |

    Scenario: The package cannot call a crate `std`, since the bindings use the one of Rust
      Given a package that uses `shop` as `std`, and `luau-vm`
      When I run `module-bindgen std` in this folder
      Then it fails with "this package calls another crate `std`, but bindings need the one of Rust"

    Scenario: A crate called `core` does not get in the way of the others
      Given a package that uses `shop` and `luau-vm`
      And the package uses another `shop` of the same version as `core`
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: A crate that does not compile is not mistaken for one of Rust's own
      Given a package that uses `shop` as `core`, and `luau-vm`
      But `shop` does not compile
      When I run `module-bindgen core` in this folder
      Then it fails with "extern location for core does not exist"

    Scenario: The bindings that the package lacks do not prevent the report
      Given a package that uses `shop` and `luau-vm`
      But the package itself does not compile
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: A build script that does not compile does not prevent it either
      Given a package that uses `shop` and `luau-vm`
      But its build script does not compile
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: The build script of the package is no crate that it uses
      Given a package that uses `shop` and `luau-vm`
      And its build script compiles
      When I run `module-bindgen build_script_build` in this folder
      Then it fails with "can't find crate for `build_script_build`"

    Scenario Outline: The report is about the crate as the program uses it, and not as a build script does
      Given a Rust crate `shop` containing:
        """
        #[cfg(not(feature = "in_words"))]
        pub fn price() -> u32 { 4 }
        #[cfg(feature = "in_words")]
        pub fn price() -> String { "four".to_owned() }
        """
      And a package that uses `shop` and `luau-vm`
      And its build script uses `shop` too, with the feature `in_words`
      And <the case>
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

      Examples:
        | the case                                                     |
        | the package has a library and a program                      |
        | the package has macros and a program                         |
        | cargo's settings have it build in a folder among its results |

    Scenario: A dynamic library is found too, though cargo can put it into the folder of its results
      Given a package that uses `shop` and `luau-vm`
      And `shop` is a dynamic library
      And cargo's settings have it build in a folder among its results
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: The report is about the system on which I run it
      Given a package that uses `shop` and `luau-vm`
      And its settings build it for `kernel.json`
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: A crate of macros has a report too, also if they print something
      Given a package that uses `shop` and `luau-vm`
      And it uses the macro `loud::shout`, which prints something
      When I run `module-bindgen loud` in this folder
      Then the report has the line "- macro `loud::shout`: not available: scripts only get functions"

    Scenario: A crate of macros can use the crate too
      Given a package that uses `shop` and `luau-vm`
      And the package is a crate of macros itself
      When I run `module-bindgen shop` in this folder
      Then the report has the line "- function `shop::price`: offered as `() -> u32`"

    Scenario: Another Rust version cannot read the crates
      Given a package that uses `shop` and `luau-vm`
      But cargo's settings name a `rustc` that answers `--version` with `rustc 1.92.0`
      When I run `module-bindgen shop` in this folder
      Then it fails with "this folder has rustc 1.92.0 for "

    Scenario: The same version for another system has other libraries
      Given a package that uses `shop` and `luau-vm`
      But cargo's settings name a `rustc` that answers `--print=host-tuple` with `sparc-unknown-linux-gnu`
      When I run `module-bindgen shop` in this folder
      Then it fails with " for sparc-unknown-linux-gnu, but module-bindgen was built with rustc 1."

    Scenario: Another cargo can say in another form which crates the package uses
      Given a package that uses `shop` and `luau-vm`
      But its `cargo` answers `--unit-graph` with `{"version":2}`
      When I run `module-bindgen shop` in this folder
      Then it fails with "this version of cargo has another form of its build plan"

    Scenario: There is no report if cargo builds nothing of the package
      Given a package that uses `shop` and `luau-vm`
      But the package only has a program, which needs a feature that is off
      When I run `module-bindgen shop` in this folder
      Then it fails with "cargo builds nothing of this package"

    Scenario: Without a package, nothing says where the crate is
      Given an empty folder
      When I run `module-bindgen shop` in this folder
      Then it fails with "could not find `Cargo.toml`"

    Scenario: A workspace can have several packages, so its folder is not enough
      Given a workspace without a package of its own
      When I run `module-bindgen shop` in this folder
      Then it fails with "this is not the folder of a package, but of a workspace"
