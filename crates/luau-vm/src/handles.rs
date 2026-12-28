//! Objects for a host's library that is written in Luau, with a metatable of the library's own.

use crate::{state::c_function, vm::Offer};

/// For a [`Module`](crate::Module).
///
/// - `with_metatable(object, metatable)` gives an [`Object`](crate::Object) another metatable than all others of its type have, and returns it. Then
///   `typeof` gives the `__type` of that, and what the object can do is only what the metatable says. It is still the same object for the functions that
///   take one, and is dropped as soon as Luau collects it.
/// - `new(metatable)` gives a new userdata with nothing in it. Unlike for those of Luau's `newproxy`, `typeof` gives the `__type` of the metatable.
pub fn handle_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![
        offer(
            c"with_metatable",
            c_function(|state| {
                if !state.is_object(1) {
                    state.refuse_type(1, c"object");
                }
                if !state.is_table(2) {
                    state.refuse_type(2, c"table");
                }
                state.return_object_with_metatable(1, 2)
            }),
        ),
        offer(
            c"new",
            c_function(|state| {
                if !state.is_table(1) {
                    state.refuse_type(1, c"table");
                }
                state.return_empty_userdata(1)
            }),
        ),
    ]
}
