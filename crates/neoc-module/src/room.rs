//! Rust ends the program when something of it needs memory and there is none, such as a container. Bindings and native modules ask for that
//! memory before the call, so that a script gets an error instead, as it does for a table. `luau-vm` has these functions from here.

use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque},
    hash::{BuildHasher, Hash},
    panic::resume_unwind,
};

/// What a script gets as its error without memory.
#[doc(hidden)]
pub const NO_MEMORY: &str = "not enough memory";

/// More than a call needs that makes an `Rc`, or adds one value to a tree, a list or a channel. With two [`Item`](crate::Item)s for
/// each entry, a part of a tree takes less than a kilobyte, and one insertion makes at most one part for each level. A channel has 31
/// values in a part.
const FOR_PARTS: usize = 16 << 10;

/// One of Rust's own containers, for [`room_for_one`] and the others.
pub trait Container {
    /// Whether one more value fits.
    fn has_room_for_one(&mut self) -> bool;
    /// Whether all that the other one has fits too.
    fn has_room_to_append(&mut self, other: &mut Self) -> bool;
    /// Whether there is memory for a new container with the values from this place on.
    fn has_room_to_split(&self, at: usize) -> bool;
    /// Whether there is memory to shrink to this capacity, or to what the values need if that is more.
    fn has_room_to_shrink(&self, to: usize) -> bool;
}

/// To be called before a function that adds a value to the container. Without memory for it, it panics with a message that a script
/// gets as its error, and nothing is shown.
///
/// ```
/// fn push(list: &mut Vec<f64>, number: f64) {
///     neoc_module::room_for_one(list);
///     list.push(number);
/// }
/// # let mut list = Vec::new();
/// # push(&mut list, 5.0);
/// ```
#[inline]
pub fn room_for_one(container: &mut impl Container) {
    if !container.has_room_for_one() {
        raise_no_memory();
    }
}

/// The same for a function that needs a few small parts at most, such as `Rc::new` or `Sender::send`.
#[inline]
pub fn room_for_parts() {
    if !has_room_for_parts() {
        raise_no_memory();
    }
}

/// The same for a function that moves all of the other container into this one, such as `append`.
#[inline]
pub fn room_to_append<C: Container>(container: &mut C, other: &mut C) {
    if !container.has_room_to_append(other) {
        raise_no_memory();
    }
}

/// The same for a function that moves the values from this place on into a new container, as `split_off` does.
#[inline]
pub fn room_to_split(container: &impl Container, at: usize) {
    if !container.has_room_to_split(at) {
        raise_no_memory();
    }
}

/// The same for `shrink_to`, or for `shrink_to_fit` with 0.
#[inline]
pub fn room_to_shrink(container: &impl Container, to: usize) {
    if !container.has_room_to_shrink(to) {
        raise_no_memory();
    }
}

/// A copy of a text, for a function that returns one that it only borrows. Without memory for it, the script gets an error, where `to_owned`
/// would end the program.
///
/// ```
/// use neoc_module::{Module, copied};
///
/// static LONGEST: &str = "pears";
/// Module::new().function("longest", || copied(LONGEST));
/// ```
pub fn copied<T: TextToCopy + ?Sized>(text: &T) -> T::Owned {
    text.try_copy().unwrap_or_else(|| raise_no_memory())
}

/// A text or bytes, for [`copied`].
pub trait TextToCopy: ToOwned {
    /// Nothing if there is no memory for it.
    fn try_copy(&self) -> Option<Self::Owned>;
}

impl TextToCopy for str {
    fn try_copy(&self) -> Option<String> {
        let mut copy = String::new();
        copy.try_reserve_exact(self.len()).ok()?;
        copy.push_str(self);
        Some(copy)
    }
}

impl TextToCopy for String {
    fn try_copy(&self) -> Option<String> {
        self.as_str().try_copy()
    }
}

impl TextToCopy for [u8] {
    fn try_copy(&self) -> Option<Vec<u8>> {
        let mut copy = Vec::new();
        copy.try_reserve_exact(self.len()).ok()?;
        copy.extend_from_slice(self);
        Some(copy)
    }
}

impl TextToCopy for Vec<u8> {
    fn try_copy(&self) -> Option<Vec<u8>> {
        self.as_slice().try_copy()
    }
}

/// Unlike a panic, this shows nothing on stderr. Every function from Rust is called where it is caught.
#[doc(hidden)]
#[cold]
pub fn raise_no_memory() -> ! {
    let message: Box<dyn Any + Send> = Box::new(NO_MEMORY);
    resume_unwind(message)
}

/// For what needs a few small parts at most, such as the text of an error.
#[doc(hidden)]
#[inline]
pub fn has_room_for_parts() -> bool {
    has_room(FOR_PARTS)
}

#[cfg(test)]
thread_local! {
    /// As if there were no memory left.
    pub(crate) static NO_ROOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the system gives this many bytes now. They are free again afterwards, for what needs them next.
#[doc(hidden)]
#[inline]
pub fn has_room(bytes: usize) -> bool {
    #[cfg(test)]
    if NO_ROOM.get() {
        return false;
    }
    Vec::<u8>::new().try_reserve_exact(bytes).is_ok()
}

/// For a container that has its values in a row.
macro_rules! rows {
    ($([$($parameters:tt)*] $Container:ty, $append:expr;)*) => {
        $(impl<$($parameters)*> Container for $Container {
            fn has_room_for_one(&mut self) -> bool {
                self.try_reserve(1).is_ok()
            }

            fn has_room_to_append(&mut self, other: &mut Self) -> bool {
                let append: fn(&mut Self, &mut Self) -> bool = $append;
                append(self, other)
            }

            fn has_room_to_split(&self, at: usize) -> bool {
                has_room(self.len().saturating_sub(at).saturating_mul(size_of::<T>()))
            }

            /// The values stay where they are, and what is behind them is given back.
            fn has_room_to_shrink(&self, _: usize) -> bool {
                true
            }
        })*
    };
}

rows! {
    [T] Vec<T>, |one, other| one.try_reserve(other.len()).is_ok();
    [T] VecDeque<T>, |one, other| one.try_reserve(other.len()).is_ok();
    // Rust adds the shorter one to the longer one, whichever that is.
    [T: Ord] BinaryHeap<T>, |one, other| {
        let (longer, shorter) = if one.len() < other.len() { (other, one) } else { (one, other) };
        longer.try_reserve(shorter.len()).is_ok()
    };
}

/// For a hash table with so many entries. Of eight places it leaves at least one empty, and it has a byte more for each.
fn bytes_in_table<Entry>(count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    let places = (count.saturating_mul(8) / 7).max(15);
    let places = places.checked_next_power_of_two().unwrap_or(usize::MAX);
    places
        .saturating_mul(size_of::<Entry>() + 1)
        .saturating_add(64)
}

macro_rules! hash_tables {
    ($([$($parameters:tt)*] $Container:ty, $Entry:ty;)*) => {
        $(impl<$($parameters)*> Container for $Container {
            fn has_room_for_one(&mut self) -> bool {
                self.try_reserve(1).is_ok()
            }

            fn has_room_to_append(&mut self, other: &mut Self) -> bool {
                self.try_reserve(other.len()).is_ok()
            }

            fn has_room_to_split(&self, at: usize) -> bool {
                has_room(bytes_in_table::<$Entry>(self.len().saturating_sub(at)))
            }

            /// Rust makes a smaller table and moves the entries. An empty one it only gives back. This also asks when the table is already as
            /// small as it can be: after some were removed, `capacity` can be as low as `len` in a table that still gets smaller.
            fn has_room_to_shrink(&self, to: usize) -> bool {
                has_room(bytes_in_table::<$Entry>(to.max(self.len()).min(self.capacity())))
            }
        })*
    };
}

hash_tables! {
    [K: Eq + Hash, V, S: BuildHasher] HashMap<K, V, S>, (K, V);
    [T: Eq + Hash, S: BuildHasher] HashSet<T, S>, T;
}

/// What is at most new in a tree with `count` entries after `added` more. Each can cut a full part in two, and one part of the level above
/// with it. But every part is at least half full, so many of them make no more than the whole tree again.
fn bytes_added_to_tree<Entry>(count: usize, added: usize) -> usize {
    if count == 0 || added == 0 {
        return 0; // Rust only swaps the two.
    }
    const ENTRIES: usize = 11;
    let of_part = ENTRIES * size_of::<Entry>() + (ENTRIES + 5) * size_of::<usize>();
    let for_each = added.saturating_mul(2 * of_part);
    let parts_in_all = count.saturating_add(added) / (ENTRIES / 2) + 1;
    let for_all = parts_in_all.saturating_mul(of_part + of_part / (ENTRIES / 2));
    for_each.min(for_all).saturating_add(FOR_PARTS)
}

/// For a tree, which has its entries in many parts.
macro_rules! trees {
    ($([$($parameters:tt)*] $Container:ty, $Entry:ty;)*) => {
        $(impl<$($parameters)*> Container for $Container {
            fn has_room_for_one(&mut self) -> bool {
                has_room(FOR_PARTS)
            }

            fn has_room_to_append(&mut self, other: &mut Self) -> bool {
                has_room(bytes_added_to_tree::<$Entry>(self.len(), other.len()))
            }

            /// Only the parts where it is cut in two are made again, one for each level.
            fn has_room_to_split(&self, _: usize) -> bool {
                has_room(FOR_PARTS)
            }

            fn has_room_to_shrink(&self, _: usize) -> bool {
                true
            }
        })*
    };
}

trees! {
    [K, V] BTreeMap<K, V>, (K, V);
    [T] BTreeSet<T>, T;
}

/// Each value has a part of its own, which stays where it is.
impl<T> Container for LinkedList<T> {
    fn has_room_for_one(&mut self) -> bool {
        has_room(FOR_PARTS)
    }

    fn has_room_to_append(&mut self, _: &mut Self) -> bool {
        true
    }

    fn has_room_to_split(&self, _: usize) -> bool {
        true
    }

    fn has_room_to_shrink(&self, _: usize) -> bool {
        true
    }
}
