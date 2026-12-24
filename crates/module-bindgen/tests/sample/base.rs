//! The crate below `sample`, as core is below std: it says what is stable, and gives a primitive
//! type its methods.
#![feature(staged_api, rustc_attrs)]
#![allow(internal_features)]
#![stable(feature = "base", since = "1.0.0")]

extern crate lower;

#[rustc_doc_primitive = "bool"]
/// The primitive type.
const _: () = ();

impl bool {
    #[rustc_allow_incoherent_impl]
    #[stable(feature = "base", since = "1.0.0")]
    pub fn count() -> u32 {
        2
    }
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

/// Two `*` bring the same function, and one of them is stable.
#[stable(feature = "base", since = "1.0.0")]
pub mod two_ways {
    #[unstable(feature = "insides", issue = "none")]
    pub use super::brought::*;
    #[stable(feature = "base", since = "1.0.0")]
    pub use super::brought::*;
}

mod brought {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn arrives() {}
}

/// Stable, but only an unstable module leads to it.
#[unstable(feature = "insides", issue = "none")]
pub mod insides {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn hidden_away() {}
}
