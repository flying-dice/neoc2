//! Compares the memory that a binding asks for with what Rust's containers then take. If they take more, a script without memory ends
//! the program. In a program of its own, because of its allocator.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet, LinkedList, VecDeque},
    fmt::Debug,
    hash::{BuildHasherDefault, DefaultHasher},
};

use luau_vm::{Container, room_for_one, room_to_append, room_to_shrink, room_to_split};

thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}

struct Counting;

fn count(bytes: isize) {
    let held = HELD.get() + bytes;
    HELD.set(held);
    MOST.set(MOST.get().max(held));
}

// SAFETY: `System` does all of it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size().cast_signed());
        // SAFETY: as above.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(-layout.size().cast_signed());
        // SAFETY: as above.
        unsafe { System.dealloc(memory, layout) }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            // The system may need both at once.
            count(new_size.cast_signed());
            count(-layout.size().cast_signed());
        } else {
            count(new_size.cast_signed() - layout.size().cast_signed());
        }
        // SAFETY: as above.
        unsafe { System.realloc(memory, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// How many bytes `room` asks for. Fails if `call` then takes more.
fn asked<C, R>(
    what: impl Debug,
    container: &mut C,
    room: impl FnOnce(&mut C),
    call: impl FnOnce(&mut C) -> R,
) -> isize {
    let before = HELD.get();
    let most_in = |step: &mut dyn FnMut()| {
        MOST.set(before);
        step();
        MOST.get() - before
    };
    let (mut room, mut call, mut result) = (Some(room), Some(call), None);
    let asked = most_in(&mut || room.take().unwrap()(container));
    let taken = most_in(&mut || result = Some(call.take().unwrap()(container)));
    assert!(taken <= asked, "{what:?} took {taken} bytes, not {asked}");
    asked
}

type Entry = [u64; 3];

/// A container and what a script can do with it.
trait Kind: Container + Default {
    const NAME: &str;
    fn add(&mut self, number: u64);
    fn append(&mut self, other: &mut Self);
    fn clear(&mut self);

    fn split_off(&mut self, _: usize) -> Option<Self> {
        None
    }

    fn shrink_to(&mut self, _: usize) {}

    fn with(numbers: impl IntoIterator<Item = u64>) -> Self {
        let mut all = Self::default();
        numbers.into_iter().for_each(|number| all.add(number));
        all
    }
}

macro_rules! kinds {
    ($($Container:ty { $add:expr, $append:expr $(, split_off: $split_off:expr)? $(, shrink_to: $shrink_to:ident)? })*) => {
        $(impl Kind for $Container {
            const NAME: &str = stringify!($Container);

            fn add(&mut self, number: u64) {
                let add: fn(&mut Self, Entry) = $add;
                add(self, [number, 0, 0]);
            }

            fn append(&mut self, other: &mut Self) {
                let append: fn(&mut Self, &mut Self) = $append;
                append(self, other);
            }

            fn clear(&mut self) {
                self.clear();
            }

            $(fn split_off(&mut self, at: usize) -> Option<Self> {
                let split_off: fn(&mut Self, usize) -> Self = $split_off;
                Some(split_off(self, at))
            })?

            $(fn shrink_to(&mut self, to: usize) {
                self.$shrink_to(to);
            })?
        })*

        #[test]
        fn no_call_takes_more_than_it_has_asked_for() {
            $(check::<$Container>();)*
        }
    };
}

kinds! {
    Vec<Entry> { Self::push, Self::append, split_off: Self::split_off, shrink_to: shrink_to }
    VecDeque<Entry> { Self::push_back, Self::append, split_off: Self::split_off, shrink_to: shrink_to }
    BinaryHeap<Entry> { Self::push, Self::append, shrink_to: shrink_to }
    LinkedList<Entry> { Self::push_back, Self::append, split_off: Self::split_off }
    BTreeMap<Entry, Entry> { |map, entry| { map.insert(entry, entry); }, Self::append, split_off: |map, at| map.split_off(&[at as u64, 0, 0]) }
    BTreeSet<Entry> { |set, entry| { set.insert(entry); }, Self::append, split_off: |set, at| set.split_off(&[at as u64, 0, 0]) }
    HashMap<Entry, Entry> { |map, entry| { map.insert(entry, entry); }, |map, other| map.extend(other.drain()), shrink_to: shrink_to }
    HashSet<Entry> { |set, entry| { set.insert(entry); }, |set, other| set.extend(other.drain()), shrink_to: shrink_to }
}

fn check<C: Kind>() {
    const MANY: u64 = 10_000;
    let name = C::NAME;
    let large = isize::try_from(MANY).unwrap() * size_of::<Entry>().cast_signed();

    let mut all = C::default();
    for number in 0..MANY {
        asked((name, "add", number), &mut all, room_for_one, |all| {
            all.add(number)
        });
    }

    let append = |what, mut one: C, mut other: C| {
        // Without the places that were still free, so that they have to grow.
        one.shrink_to(0);
        other.shrink_to(0);
        let (one, other) = (&mut one, &mut other);
        let both = &mut (one, other);
        asked(
            (name, "append", what),
            both,
            |(one, other)| room_to_append(*one, *other),
            |(one, other)| one.append(other),
        )
    };
    let spread = |count: u64| {
        (0..count)
            .rev()
            .map(move |number| number * (MANY / count.max(1)) * 10 + 5)
    };
    let in_order = |count: u64| (0..count).map(|number| number * 10);
    // Six of each seven of these are together in a part of a tree, the seventh is above them. Five more between the first two make the
    // part full. Then one more cuts it in two, for every part if there are so many.
    let full =
        || in_order(MANY).chain((0..MANY / 7).flat_map(|part| (1..=5).map(move |n| part * 70 + n)));
    let one_for_each_part = |count: u64| (0..count).map(|part| part * 70 + 6);
    for few in [0, 1, 2, 50, 1_000, MANY / 7, MANY / 2, MANY] {
        append(
            ("few to many", few),
            C::with(in_order(MANY)),
            C::with(spread(few)),
        );
        append(
            ("many to few", few),
            C::with(spread(few)),
            C::with(in_order(MANY)),
        );
        append(
            ("few to full parts", few),
            C::with(full()),
            C::with(one_for_each_part(few)),
        );
        append(("behind", few), C::with(0..MANY), C::with(MANY..MANY + few));
        append(("the same", few), C::with(0..MANY), C::with(0..few));
        append(
            ("backwards", few),
            C::with(in_order(MANY).rev()),
            C::with(spread(few)),
        );
    }
    // Room for a few more is there already, or is small. Only a full row or table moves to another place.
    let mut roomy = C::with(0..MANY + 2);
    let few = asked(
        (name, "append", "to a roomy one"),
        &mut roomy,
        |all| room_to_append(all, &mut C::with([MANY * 2])),
        |_| {},
    );
    assert!(
        few < large / 10,
        "{name} asks for {few} bytes to append one value"
    );

    for at in [0, 1, MANY / 2, MANY - 1, MANY] {
        let at = usize::try_from(at).unwrap();
        let mut all = C::with(0..MANY);
        let asked = asked(
            (name, "split_off", at),
            &mut all,
            |all| room_to_split(all, at),
            |all| all.split_off(at),
        );
        // This one is not offered for a hash table.
        let is_few = at + 1 >= MANY as usize;
        assert!(
            !is_few || asked < large / 10,
            "{name} asks for {asked} bytes to split off few values"
        );
    }

    for left in [0, 1, 7, 100, MANY / 2, MANY] {
        for to in [0, 3, 14, 15, 1_000, MANY as usize, 10 * MANY as usize] {
            let mut all = C::with(0..MANY);
            all.clear();
            (0..left).for_each(|number| all.add(number));
            let asked = asked(
                (name, "shrink_to", left, to),
                &mut all,
                |all| room_to_shrink(all, to),
                |all| all.shrink_to(to),
            );
            assert!(
                left + to as u64 > 0 || asked == 0,
                "{name} asks for {asked} bytes to give all back"
            );
        }
    }
}

/// So `capacity` does not say that a table stays as it is, and `room_to_shrink` has to ask.
#[test]
fn a_table_without_free_places_can_still_shrink() {
    // The same places in every run.
    let mut all: HashSet<u64, BuildHasherDefault<DefaultHasher>> = (0..14_336).collect();
    all.shrink_to_fit();
    let places_before = all.capacity();
    for number in 0..14_336 {
        // Where others are close by, the place of a removed one stays taken.
        all.remove(&number);
        if all.capacity() > all.len() {
            all.insert(number);
        }
    }
    for number in 14_336.. {
        if all.capacity() == all.len() {
            break;
        }
        all.insert(number);
    }
    assert!(all.len() < places_before / 2, "{} are left", all.len());
    asked(
        "shrink_to_fit",
        &mut all,
        |all| room_to_shrink(all, 0),
        |all| {
            let before = HELD.get();
            all.shrink_to_fit();
            assert!(MOST.get() > before, "no smaller table was made");
        },
    );
}
