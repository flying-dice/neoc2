//! Two versions of one crate, which only `cfg(new)` tells apart.

#[cfg(not(new))]
pub fn price() -> u32 {
    0
}

#[cfg(new)]
pub fn price() -> i32 {
    0
}
#[cfg(new)]
pub use old::price as old_price;
