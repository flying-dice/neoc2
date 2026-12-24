//! std has a crate of this name for itself, which no `use` can mean. So the name is clear.
#![feature(rustc_attrs)]
#![allow(internal_features)]

#[rustc_doc_primitive = "array"]
/// `base` describes the type too.
const _: () = ();

pub fn capacity() -> u32 {
    0
}
