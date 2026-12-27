//! Userdata for a host's library that is written in Luau. Unlike those of Luau's `newproxy`, `typeof` gives the `__type` of their metatable.

use crate::{state::c_function, vm::Offer};

/// For a [`Module`](crate::Module).
///
/// - `with_metatable(metatable)` gives a new userdata with nothing in it.
pub fn handle_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![offer(
        c"with_metatable",
        c_function(|state| {
            if !state.is_table(1) {
                state.refuse_type(1, c"table");
            }
            state.return_empty_userdata(1)
        }),
    )]
}
