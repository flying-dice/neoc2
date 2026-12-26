//! What Lute's `crypto` has in its table `hash`: a value for each hash function, which only says which one is meant. Scripts can
//! do no more with it than with the light userdata that Lute has here. It is no light one, because Luau would give it the metatable of
//! our integers.

use std::ffi::CStr;

use crate::{state::c_function, tags::userdata::HASH, vm::Offer};

/// The name of each that Lute has, and the key under which the VM keeps the value for it. In the value is its place here, a `usize`.
const HASHES: [(&str, &CStr); 5] = [
    ("md5", c"luau-vm.hash.md5"),
    ("sha1", c"luau-vm.hash.sha1"),
    ("sha256", c"luau-vm.hash.sha256"),
    ("sha512", c"luau-vm.hash.sha512"),
    ("blake2b256", c"luau-vm.hash.blake2b256"),
];

/// The values of Lute's `crypto.hash`. For a [`Module`](crate::Module).
///
/// - `hash_of_name(name)` gives the one for a hash function, always the same, and `name_of_hash(value)` its name. Both give `nil` for anything else.
pub fn hash_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![
        offer(
            c"hash_of_name",
            c_function(|state| {
                let name = if state.is_text(1) { state.text(1) } else { b"" };
                let mut hashes = HASHES.iter().enumerate();
                match hashes.find(|(_, (hash, _))| hash.as_bytes() == name) {
                    // SAFETY: nothing else makes any with this tag. It has no destructor, and `place` is always a `usize`.
                    Some((place, (_, key))) => unsafe {
                        state.return_kept_userdata(HASH, key, place)
                    },
                    None => state.return_nil(),
                }
            }),
        ),
        offer(
            c"name_of_hash",
            c_function(|state| {
                // SAFETY: `hash_of_name` puts a `usize` in them, and nothing else makes any.
                let place = unsafe { state.userdata::<usize>(HASH, 1) };
                match place.and_then(|place| HASHES.get(place)) {
                    Some((name, _)) => state.return_text(name.as_bytes()),
                    None => state.return_nil(),
                }
            }),
        ),
    ]
}
