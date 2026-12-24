//! Two versions of one crate. `--cfg=new` compiles the new one. The condition in `doc(cfg(..))` compiles nothing: it
//! is for the report, where all items of the crate have it.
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
