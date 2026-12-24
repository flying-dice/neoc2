//! The crate below the samples, as core is below std: it says what is stable, and gives a primitive
//! type its methods.
#![feature(staged_api, rustc_attrs)]
#![allow(internal_features)]
#![stable(feature = "base", since = "1.0.0")]

extern crate lower;

#[rustc_doc_primitive = "bool"]
/// The primitive type.
const _: () = ();

#[rustc_doc_primitive = "array"]
/// Only rustdoc calls it so. Rust source needs a type such as `<[u8; 4]>`.
const _: () = ();

mod methods {
    impl<T, const LENGTH: usize> [T; LENGTH] {
        #[rustc_allow_incoherent_impl]
        #[stable(feature = "base", since = "1.0.0")]
        pub fn length_of_an_array(&self) -> usize {
            LENGTH
        }

        /// The crate has this function too, but only `<[T; LENGTH]>` leads to it.
        #[rustc_allow_incoherent_impl]
        #[stable(feature = "base", since = "1.0.0")]
        pub fn length_of_every_array() -> usize {
            LENGTH
        }
    }

    impl bool {
        #[rustc_allow_incoherent_impl]
        #[stable(feature = "base", since = "1.0.0")]
        pub fn count() -> u32 {
            2
        }
    }
}

#[stable(feature = "base", since = "1.0.0")]
pub mod bool {
    /// Not [`bool::count`]. With this link, rustdoc gives the method the path of this function, as in core
    /// with `from_u32` of `char`.
    #[stable(feature = "base", since = "1.0.0")]
    pub fn count(_: u32) {}
}

#[stable(feature = "base", since = "1.0.0")]
pub mod primitive {
    #[stable(feature = "base", since = "1.0.0")]
    pub use bool;
}

#[stable(feature = "base", since = "1.0.0")]
pub mod text {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn shout(text: &str) -> String {
        text.to_uppercase()
    }

    #[unstable(feature = "whisper", issue = "none")]
    pub fn whisper(text: &str) -> String {
        text.to_lowercase()
    }

    /// Only this crate can use the constructor.
    #[stable(feature = "base", since = "1.0.0")]
    #[non_exhaustive]
    pub struct Unfinished;

    /// It has two functions of one name, and rustc cannot tell which of them `Voice::is_low` is. So only
    /// rustdoc says that they are unstable.
    #[stable(feature = "base", since = "1.0.0")]
    pub struct Voice<T>(T);

    impl Voice<u8> {
        #[unstable(feature = "whisper", issue = "none")]
        pub fn is_low() -> bool {
            true
        }
    }

    impl Voice<u16> {
        #[unstable(feature = "whisper", issue = "none")]
        pub fn is_low() -> bool {
            false
        }
    }
}

/// An alias that only this crate's JSON explains.
#[stable(feature = "base", since = "1.0.0")]
pub type Outcome<T> = Result<T, Failure>;

#[stable(feature = "base", since = "1.0.0")]
#[derive(Debug)]
pub struct Failure;

#[stable(feature = "base", since = "1.0.0")]
impl std::fmt::Display for Failure {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Ok(())
    }
}

#[stable(feature = "base", since = "1.0.0")]
impl std::error::Error for Failure {}

#[stable(feature = "base", since = "1.0.0")]
#[derive(Debug)]
pub enum Kind {
    #[stable(feature = "base", since = "1.0.0")]
    Broken,
}

impl Failure {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn kind(&self) -> Kind {
        Kind::Broken
    }
}

/// rustc looks at what a path names: at the module, the type and the function. It does not look at the
/// `use` or the `impl` that they come from.
#[stable(feature = "base", since = "1.0.0")]
pub mod stability {
    #[stable(feature = "base", since = "1.0.0")]
    pub struct Cursor;

    #[unstable(feature = "insides", issue = "none")]
    impl Cursor {
        #[stable(feature = "base", since = "1.0.0")]
        pub fn count() -> u32 {
            0
        }

        #[stable(feature = "base", since = "1.0.0")]
        pub fn method(&self) {}

        pub fn as_unstable_as_the_block<T: ToString>(_: T) {}
        pub fn method_as_unstable_as_the_block(&self) {}
    }

    #[unstable(feature = "insides", issue = "none")]
    pub use super::text::shout as renamed;
    #[unstable(feature = "insides", issue = "none")]
    pub use self::brought::*;
    mod brought {
        #[stable(feature = "base", since = "1.0.0")]
        pub fn arrives() {}
    }

    /// Only the function is there for everybody.
    #[unstable(feature = "insides", issue = "none")]
    pub mod area {}
    #[stable(feature = "base", since = "1.0.0")]
    pub fn area() {}

    /// rustc cannot find it, but it would be unstable anywhere.
    #[cfg(feature = "off")]
    #[unstable(feature = "insides", issue = "none")]
    pub fn nowhere() {}

    /// rustc cannot find it either, but it would be stable: rustc looks at the function, and not at the
    /// `use`.
    #[cfg(feature = "off")]
    #[unstable(feature = "insides", issue = "none")]
    pub use self::behind::nowhere_either;

    /// Neither way works: rustc finds the first one only, which is unstable.
    #[unstable(feature = "insides", issue = "none")]
    pub mod somewhere {
        #[stable(feature = "base", since = "1.0.0")]
        pub use super::behind::found_once;
    }
    #[cfg(feature = "off")]
    pub use self::behind::found_once;

    /// Two unstable ways, each with a feature of its own.
    #[unstable(feature = "one", issue = "none")]
    pub mod one {
        #[stable(feature = "base", since = "1.0.0")]
        pub use super::behind::{Object, function};
    }
    #[unstable(feature = "two", issue = "none")]
    pub mod two {
        #[stable(feature = "base", since = "1.0.0")]
        pub use super::behind::{Object, function};
    }
    mod behind {
        #[stable(feature = "base", since = "1.0.0")]
        pub fn nowhere_either() {}
        #[stable(feature = "base", since = "1.0.0")]
        pub fn found_once() {}
        #[stable(feature = "base", since = "1.0.0")]
        pub fn function() {}
        #[stable(feature = "base", since = "1.0.0")]
        pub struct Object;
    }
}

/// Only an unstable module leads to these stable functions. rustc lets two through.
#[unstable(feature = "insides", issue = "none")]
pub mod insides {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn hidden_away() {}
    #[stable(feature = "base", since = "1.0.0")]
    #[rustc_allowed_through_unstable_modules(message = "use `text`", module = "text")]
    pub unsafe fn let_through() {}
    #[stable(feature = "base", since = "1.0.0")]
    #[rustc_allowed_through_unstable_modules(message = "use `text`", module = "text")]
    pub unsafe fn generic_let_through<T>() {}
}
