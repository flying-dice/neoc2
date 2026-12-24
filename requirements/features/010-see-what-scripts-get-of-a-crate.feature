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
        pub fn is_open() -> bool { true }
        pub fn price(_name: &str) -> Result<u32, UnknownName> { Err(UnknownName) }
        #[derive(Debug)]
        pub struct UnknownName;
        impl std::error::Error for UnknownName {}
        impl std::fmt::Display for UnknownName {
            fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("unknown") }
        }
        pub fn order(_name: &str) -> Result<u32, SoldOut> { Err(SoldOut) }
        pub struct SoldOut;
        pub fn end() {}
        #[cfg(target_os = "none")]
        pub fn only_elsewhere() {}
        """
      When I ask for the report of `shop`

    Scenario: The report lists what rustdoc saw of the crate
      Then the report lists only:
        """
        - module `shop`: offered
        - struct `shop::SoldOut`: not available yet: it is or uses a Rust object
        - struct `shop::UnknownName`: not available yet: it is or uses a Rust object
        - function `shop::end`: offered as `() -> ()`, which a script writes as `["end"]`
        - function `shop::is_open`: not available yet: it uses a `bool`
        - function `shop::order`: not available yet: it fails with a type that does not always implement `Error`
        - function `shop::peek`: not available: it is unsafe
        - function `shop::price`: offered as `(&str) -> u32, or the error 'unknown_name'`
        - function `shop::shout`: offered as `(&str) -> String`
        """

    Scenario: The report says how much is missing
      Then the report has the line "| all | 4 | 4 | 1 |"
      And the report has the line "| function | 3 | 2 | 1 |"
      And the report has the line "| struct | 0 | 2 | 0 |"
      And the report has the line "| it uses a `bool` | 1 | 1 |"

    Scenario: The report says what rustdoc leaves out
      Then the report has the line "Not listed, because rustdoc does not tell about it: what is `#[doc(hidden)]`, methods in `impl dyn Trait`, and what a crate adds to slices, arrays, references and raw pointers of another one."

  Rule: rustc says what is offered

    Scenario: What Rust refuses has the reason in Rust's own words
      Given a Rust crate `names` containing:
        """
        pub fn keep_for_ever(_name: &'static str) {}
        """
      When I ask for the report of `names`
      Then the report lists only:
        """
        - module `names`: offered
        - function `names::keep_for_ever`: not available: rustc refuses it: borrowed data escapes outside of function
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
        - module `labels`: offered
        - function `labels::half`: offered as `(f64) -> f64`
        - function `labels::label`: offered as `(f64) -> String` or `(&str) -> String`
        - function `labels::length`: offered as `(&str) -> usize`
        - function `labels::longest`: not available yet: its caller chooses a type, and rustc refuses the call with `f64` as well as with `&str`
        """

    Scenario: What only the documentation has is not available yet
      Given a Rust crate `network` containing:
        """
        #[cfg(doc)]
        pub fn connect() {}
        """
      When I ask for the report of `network`
      Then the report lists only:
        """
        - module `network`: offered
        - function `network::connect`: not available yet: the compiled crate does not have it, as on another system or without a feature
        """

  Rule: Scripts use the names of the crate

    @next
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
      Then the report has the line "- function `clocks::Clock::now`: offered as `() -> u64`"

    Scenario: What is inside a module is listed once, under the module's first path
      Given a Rust crate `house` containing:
        """
        pub mod kitchen { pub fn cook() {} }
        pub mod tour { pub use crate::kitchen as first_room; }
        """
      When I ask for the report of `house`
      Then the report lists only:
        """
        - module `house`: offered
        - module `house::kitchen`: offered; also `house::tour::first_room`
        - function `house::kitchen::cook`: offered as `() -> ()`
        - module `house::tour`: offered
        """

    Scenario: A function that shares one of its paths with a module is offered under the other one
      Given a Rust crate `drawing` containing:
        """
        pub mod shapes { pub fn area(side: f64) -> f64 { side * side } }
        pub use shapes::area;
        pub mod area {}
        """
      When I ask for the report of `drawing`
      Then the report lists only:
        """
        - module `drawing`: offered
        - module `drawing::area`: offered
        - function `drawing::area`: not available yet: another item has the same path
        - module `drawing::shapes`: offered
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
        - module `shelf`: offered
        - struct `shelf::Box`: not available yet: it is or uses a Rust object
        - function `shelf::Box::size`: not available: rustc refuses it: multiple applicable items in scope
        - function `shelf::Box::size`: not available: rustc refuses it: multiple applicable items in scope
        """
      And the report has the line "An item has one line for each different answer that its paths have. Paths that do not work are only listed if none does. Different items with the same path have a line each, even if the lines are the same."

    Scenario: A crate can have a keyword of Rust as its name
      Given a Rust crate `gen` containing:
        """
        pub fn next_number() -> u32 { 4 }
        """
      When I ask for the report of `gen`
      Then the report lists only:
        """
        - module `gen`: offered
        - function `gen::next_number`: offered as `() -> u32`
        """

  Rule: There is no report of what the bindgen cannot work with

    Background:
      Given a Rust crate `shop` containing:
        """
        pub fn shout(text: &str) -> String { text.to_uppercase() }
        pub struct Till;
        impl Till { pub fn close() {} }
        """

    Scenario Outline: A file that names what it does not describe is refused
      Given rustdoc's file for `shop` has lost the description of `<item>`
      When I ask for the report of `shop`
      Then it fails with "it names an item that it does not describe"

      Examples: The crate itself, a function, and a method
        | item  |
        | shop  |
        | shout |
        | close |

    Scenario: A file with a name that Rust would not take is refused
      Given rustdoc's file for `shop` calls `shout` `shout; pub mod more`
      When I ask for the report of `shop`
      Then it fails with "`shout; pub mod more` cannot be a name in Rust"

    Scenario Outline: A crate that is called like one of Rust's own is refused
      Given a Rust crate `<name>` containing:
        """
        pub mod string { pub struct String; }
        """
      When I ask for the report of `<name>`
      Then it fails with "a crate called `std`, `core` or `alloc` is not Rust's own"

      Examples:
        | name  |
        | alloc |
        | core  |

    Scenario: Two files of one crate are refused
      When I ask for the report of `shop` with another file of `shop`
      Then it fails with "another file describes a crate `shop` too"

    Scenario: Without the compiled crate there is no report
      Given the compiled `shop` is lost
      When I ask for the report of `shop`
      Then it fails with "can't find crate for `shop`"

    Scenario: A file in another version of rustdoc's format is refused
      Given rustdoc's file for `shop` has format version 1
      When I ask for the report of `shop`
      Then it fails with "expected, got 1"
