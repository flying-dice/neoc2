//! The crate below `sample`, as core is below std: it says what is stable, and gives a primitive
//! type its methods.
#![feature(staged_api, rustc_attrs)]
#![allow(internal_features)]
#![stable(feature = "base", since = "1.0.0")]

#[rustc_doc_primitive = "u32"]
/// The primitive type.
const _: () = ();

impl u32 {
    #[rustc_allow_incoherent_impl]
    #[stable(feature = "base", since = "1.0.0")]
    pub fn doubled(self) -> u32 {
        self * 2
    }
}

#[stable(feature = "base", since = "1.0.0")]
pub mod primitive {
    #[stable(feature = "base", since = "1.0.0")]
    pub use u32;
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
pub struct Failure;

impl Failure {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn kind(&self) -> &str {
        "broken"
    }
}

/// Stable, but only an unstable module leads to it.
#[unstable(feature = "insides", issue = "none")]
pub mod insides {
    #[stable(feature = "base", since = "1.0.0")]
    pub fn hidden_away() {}
}
