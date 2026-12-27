//! Rust ends the program when something of it needs memory and there is none, such as a container. Bindings ask for that memory before the call,
//! so that a script gets an error instead, as it does for a table.

use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque},
    hash::{BuildHasher, Hash},
    panic::resume_unwind,
};

use crate::state::NO_MEMORY;

/// More than a call needs that makes an `Rc`, or adds one value to a tree, a list or a channel. With two [`Item`](crate::Item)s for
/// each entry, a part of a tree takes less than a kilobyte, and one insertion makes at most one part for each level. A channel has 31
/// values in a part.
const FOR_PARTS: usize = 16 << 10;

/// One of Rust's own containers, for [`room_for_one`] and the others.
pub trait Container {
    /// Whether one more value fits.
    fn has_room_for_one(&mut self) -> bool;
    /// Whether all that the other one has fits too.
    fn has_room_for_all_of(&mut self, other: &Self) -> bool;
    /// Whether there is memory for the values in another place.
    fn has_room_for_copy(&self) -> bool;
}

/// To be called before a function that adds a value to the container. Without memory for it, it panics with a message that a script
/// gets as its error, and nothing is shown.
///
/// ```
/// let mut vm = luau_vm::Vm::new()?;
/// vm.offer(c"list", || luau_vm::Object::new(Vec::<f64>::new()))?;
/// vm.offer(c"push", |list: &mut Vec<f64>, number: f64| {
///     luau_vm::room_for_one(list);
///     list.push(number);
/// })?;
/// vm.run(c"=example", b"push(list(), 5)")?;
/// # Ok::<(), luau_vm::Error>(())
/// ```
pub fn room_for_one(container: &mut impl Container) {
    if !container.has_room_for_one() {
        raise_no_memory();
    }
}

/// The same for a function that needs a few small parts at most, such as `Rc::new` or `Sender::send`.
pub fn room_for_parts() {
    if !has_room_for_parts() {
        raise_no_memory();
    }
}

/// The same for a function that moves all of the other container into this one, such as `append`.
pub fn room_for_all_of<C: Container>(container: &mut C, other: &C) {
    if !container.has_room_for_all_of(other) {
        raise_no_memory();
    }
}

/// The same for a function that moves values of the container to another place in memory, such as `split_off`.
pub fn room_for_copy(container: &impl Container) {
    if !container.has_room_for_copy() {
        raise_no_memory();
    }
}

/// Unlike a panic, this shows nothing on stderr. Every function from Rust is called where it is caught.
#[cold]
pub(crate) fn raise_no_memory() -> ! {
    let message: Box<dyn Any + Send> = Box::new(NO_MEMORY);
    resume_unwind(message)
}

pub(crate) fn has_room_for_parts() -> bool {
    has_room(FOR_PARTS)
}

/// Whether the system gives this many bytes now. They are free again afterwards, for what needs them next.
pub(crate) fn has_room(bytes: usize) -> bool {
    Vec::<u8>::new().try_reserve_exact(bytes).is_ok()
}

/// For so many entries in the parts of a tree, which are at least half full, with what else is in a part.
const fn bytes_in_tree<Entry>(count: usize) -> usize {
    let of_entry = size_of::<Entry>() + 2 * size_of::<usize>();
    count.saturating_mul(2 * of_entry).saturating_add(FOR_PARTS)
}

/// For a container that can say itself whether more fit. `Entry` is what it has for each value.
macro_rules! with_try_reserve {
    ($([$($parameters:tt)*] $Container:ty, $Entry:ty;)*) => {
        $(impl<$($parameters)*> Container for $Container {
            fn has_room_for_one(&mut self) -> bool {
                self.try_reserve(1).is_ok()
            }

            fn has_room_for_all_of(&mut self, other: &Self) -> bool {
                self.try_reserve(other.len()).is_ok()
            }

            fn has_room_for_copy(&self) -> bool {
                // A hash table has a byte more for each place, and up to twice as many places as it says.
                has_room(self.capacity().saturating_mul(2 * (size_of::<$Entry>() + 1)))
            }
        })*
    };
}

with_try_reserve! {
    [T] Vec<T>, T;
    [T] VecDeque<T>, T;
    [T: Ord] BinaryHeap<T>, T;
    [K: Eq + Hash, V, S: BuildHasher] HashMap<K, V, S>, (K, V);
    [T: Eq + Hash, S: BuildHasher] HashSet<T, S>, T;
}

/// For a tree, which has its entries in many parts.
macro_rules! trees {
    ($([$($parameters:tt)*] $Container:ty, $Entry:ty;)*) => {
        $(impl<$($parameters)*> Container for $Container {
            fn has_room_for_one(&mut self) -> bool {
                has_room(FOR_PARTS)
            }

            fn has_room_for_all_of(&mut self, other: &Self) -> bool {
                // To join two trees, Rust makes a new one.
                has_room(bytes_in_tree::<$Entry>(self.len().saturating_add(other.len())))
            }

            fn has_room_for_copy(&self) -> bool {
                // Only the parts where it is cut in two are made again, one for each level.
                has_room(FOR_PARTS)
            }
        })*
    };
}

trees! {
    [K, V] BTreeMap<K, V>, (K, V);
    [T] BTreeSet<T>, T;
}

impl<T> Container for LinkedList<T> {
    fn has_room_for_one(&mut self) -> bool {
        has_room(FOR_PARTS)
    }

    /// The parts stay where they are.
    fn has_room_for_all_of(&mut self, _: &Self) -> bool {
        true
    }

    fn has_room_for_copy(&self) -> bool {
        true
    }
}
