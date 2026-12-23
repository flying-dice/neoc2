//! The crate below `base`, as alloc is below std: it adds to a primitive type that only `base`
//! describes. So its own JSON has nothing about that, and `base`'s has it.
#![feature(rustc_attrs)]
#![allow(internal_features)]

impl bool {
    #[rustc_allow_incoherent_impl]
    pub fn count_below() -> u32 {
        2
    }
}
