//! The crate below the samples, as core is below std: it says what is stable, and gives a primitive
//! type its methods.
#![feature(staged_api, rustc_attrs)]
#![allow(internal_features)]
#![stable(feature = "base", since = "1.0.0")]

extern crate lower;

mod methods {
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
    /// Not the function of the type.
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

    /// It has two functions of one name, and both are unstable.
    #[stable(feature = "base", since = "1.0.0")]
    pub struct Voice<T>(T);

    /// As core has `NonZeroU8`, which std passes on.
    #[stable(feature = "base", since = "1.0.0")]
    pub type ByteVoice = Voice<u8>;

    impl<T> Voice<T> {
        #[stable(feature = "base", since = "1.0.0")]
        pub fn size() -> f64 {
            1.0
        }
    }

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
        pub fn function() {}
        #[stable(feature = "base", since = "1.0.0")]
        pub struct Object;
    }
}

/// Only an unstable module leads to this stable function.
#[unstable(feature = "insides", issue = "none")]
pub mod insides {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn hidden_away() {}
}
