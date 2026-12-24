//! Two versions of one crate, which only `cfg(new)` tells apart. All of it has a condition.
#![feature(doc_cfg)]
#![doc(cfg(feature = "prices"))]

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
