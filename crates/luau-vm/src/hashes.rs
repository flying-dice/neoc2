//! What Lute's `crypto` has in its table `hash`: a value for each hash function, which only says which one is meant. Scripts can
//! do no more with it than with the light userdata that Lute has here. It is no light one, because Luau would give it the metatable of
//! our integers.

use std::ffi::CStr;

use crate::{state::c_function, tags::userdata::HASH, vm::Offer};

/// Those that Lute has. In the value for each is its place here.
const NAMES: [&CStr; 5] = [c"md5", c"sha1", c"sha256", c"sha512", c"blake2b256"];

/// The values of Lute's `crypto.hash`. For a [`Module`](crate::Module).
///
/// - `hash_of_name(name)` gives a new one for a hash function, and `name_of_hash(value)` its name. Both give `nil` for anything else.
pub fn hash_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![
        offer(
            c"hash_of_name",
            c_function(|state| {
                let name = state.text(1);
                let is_known = |known: &&CStr| known.to_bytes() == name;
                match NAMES.iter().position(is_known) {
                    Some(place) => state.return_userdata(HASH, place),
                    None => state.return_nil(),
                }
            }),
        ),
        offer(
            c"name_of_hash",
            c_function(|state| {
                // SAFETY: `hash_of_name` puts a `usize` in them, and nothing else makes any.
                let place = unsafe { state.userdata::<usize>(HASH, 1) };
                match place.and_then(|place| NAMES.get(place)) {
                    Some(name) => state.return_text(name.to_bytes()),
                    None => state.return_nil(),
                }
            }),
        ),
    ]
}
