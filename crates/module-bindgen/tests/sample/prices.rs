//! Two versions of one crate, which only `cfg(new)` tells apart.
//!
//! It is also built as `hashbrown`. `std` brings a private crate of that name, which must not make
//! this one ambiguous.

#[cfg(not(new))]
pub type Amount = u32;
#[cfg(new)]
pub type Amount = bool;

#[cfg(not(new))]
pub fn price() -> u32 {
    0
}
#[cfg(new)]
pub fn price() -> i32 {
    0
}
