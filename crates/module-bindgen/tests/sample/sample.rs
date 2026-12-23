//! One public item of each case that the rules tell apart.
#![feature(doc_cfg)]

pub use base::{insides, primitive, text};
/// The file that explains this one is not given to the bindgen.
pub use std::mem::swap;

/// Offered.
pub mod offered {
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

    pub fn borrows_through_an_alias<'a>(text: &'a str) -> Lent<'a> {
        text
    }

    pub type Lent<'x> = &'x str;

    pub fn ties_one_type_to_another<I: Iterator<Item = T>, T>(_: I) {}

    pub fn open<P: AsRef<str>, Q>(_: P, _: P, _: Q, _: impl Copy) {}

    #[doc(cfg(windows))]
    pub fn only_on_windows() {}

    #[derive(Debug)]
    pub struct HTTPParseError;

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

    #[cfg(target_arch = "x86_64")]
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

    pub fn names_whose_item<I: Iterator>(_: I::Item) {}

    pub fn names_a_constant<const N: usize>(_: [u8; N]) {}

    pub static mut CHANGES: u32 = 0;
}

pub mod not_yet {
    use std::path::{Path, PathBuf};

    pub fn any_value<T>(value: T) -> T {
        value
    }

    pub fn any_type_that_fits<T: Into<U>, U>(_: T) {}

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

    pub async fn later() {}

    #[rustfmt::skip]
    pub fn many(_: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8, _: u8) {}

    pub const CONSTANT: u32 = 0;
    pub static STATIC: u32 = 0;
    pub type Alias = u32;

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

    /// An implementation is counted.
    impl Trait for Object {
        const CONSTANT: u32 = 0;
        type Type = u32;
        fn method(&self) {}
    }

    impl Object {
        pub fn consumed(self) {}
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

    pub enum Choice {
        Unit,
        Holds(u32),
        Names { field: u32 },
    }

    pub union Overlap {
        pub whole: u32,
    }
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

/// Not even Rust knows which one `twice::ambiguous` is.
pub mod twice {
    pub use self::{first::*, second::*};

    pub mod first {
        pub fn ambiguous() {}
    }
    pub mod second {
        pub fn ambiguous() {}
    }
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

pub mod renamed {
    pub use crate::offered::nothing as nought;
}
