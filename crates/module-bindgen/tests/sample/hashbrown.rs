//! std has a crate of this name for itself, which no `use` can mean. So the name is clear.
#![feature(rustc_attrs)]
#![allow(internal_features)]

#[rustc_doc_primitive = "array"]
/// `base` describes the type too.
const _: () = ();

#[rustc_doc_primitive = "bool"]
/// `base` describes this one too, and so repeats what core adds to it, such as `then`.
const _: () = ();

pub fn capacity() -> u32 {
    0
}
