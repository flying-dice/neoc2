//! What a script puts into a container of a library, such as a map.

use std::{
    cell::Cell,
    cmp::Ordering,
    hash::{Hash, Hasher},
    ops::Deref,
    sync::Arc,
};

use crate::{
    interface::{self, List, Payload, Returned, kind},
    room::{copied, has_room, raise_no_memory},
    typed::{Argument, Sealed, Single, Value, owned},
};

/// A boolean, a number, a text or a 64-bit integer from a script. A library is compiled before anybody has written a script, so this
/// stands for whichever of these the script chooses, as in `BTreeMap<Item, Item>`. It cannot be a table, a function, an
/// [`Object`](crate::Object) or `nil`. A script gets back the value that it passed in, of the same type.
///
/// Items have one order: booleans, numbers, texts by their bytes. Numbers and integers are ordered together by their exact value, and
/// equal ones are one item: `5` is `5`, whatever its type, and `-0` is `0`. NaN comes after all other numbers, and equals itself. A
/// function that compares what it takes should take a [`Key`], which refuses NaN. This is the order of `Item` in `luau-vm`.
///
/// Without memory for the copy of a text, the script gets an error before the function runs. An [`Object`](crate::Object) that the function
/// was to take is dropped then, as if the function had failed.
///
/// A clone shares the text. `neoc` does not count what the library keeps for the memory limit of the script.
///
/// ```
/// use std::collections::{BTreeMap, btree_map};
///
/// use neoc_module::{Item, Key, Methods, Module, Object, ScriptObject};
///
/// struct Map(BTreeMap<Item, Item>);
///
/// impl<'a> IntoIterator for &'a Map {
///     type Item = &'a Item;
///     type IntoIter = btree_map::Keys<'a, Item, Item>;
///
///     fn into_iter(self) -> Self::IntoIter {
///         self.0.keys()
///     }
/// }
///
/// impl ScriptObject for Map {
///     const NAME: &'static str = "Map";
///
///     fn methods(methods: Methods<Self>) -> Methods<Self> {
///         methods
///             .add("insert", |map: &mut Map, key: Key, value: Item| {
///                 // So that a script gets an error where Rust would end the program without memory.
///                 neoc_module::room_for_parts();
///                 map.0.insert(key.0, value)
///             })
///             .add("get", |map: &Map, key: Key| map.0.get(&key.0).cloned())
///             .add("remove", |map: &mut Map, key: Key| map.0.remove(&key.0))
///             .add("len", |map: &Map| map.0.len())
///             .iterable(Item::clone)
///     }
/// }
///
/// neoc_module::export!(|| Module::new().function("map", || Object::new(Map(BTreeMap::new()))));
/// # assert!(!neoc_module_v2().is_null());
/// ```
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item(Held);

/// A text is in an `Arc`, because a function on another thread has its result freed wherever `neoc` likes, while the library can still
/// have a clone. A `Vec`, because [`shared`] can ask for its memory and keep it.
type Held = Scalar<Integer, Arc<Vec<u8>>>;

/// A library can keep any number of these, and `Arc` ends the program without memory. So this asks for room first, and a script gets an
/// error, as with an item in a program.
fn shared(text: &[u8]) -> Arc<Vec<u8>> {
    let copy = copied(text);
    // For the `Arc`: its counts and the `Vec`.
    if !has_room(size_of::<Vec<u8>>() + 2 * size_of::<usize>()) {
        raise_no_memory();
    }
    Arc::new(copy)
}

/// Which type it was, so that the script gets it back.
#[derive(Clone, Copy)]
enum Integer {
    U64(u64),
    I64(i64),
}

impl Whole for Integer {
    fn value(self) -> i128 {
        match self {
            Self::U64(value) => value.into(),
            Self::I64(value) => value.into(),
        }
    }
}

/// An [`Item`] that a function compares with others. A script that passes NaN gets an error, as with a key of a Luau table.
pub struct Key(pub Item);

/// Any value of a script, for a function that does nothing with it but take it, such as Rust's `drop`. An object is gone for the
/// script, and is freed once the function has returned if this was dropped, so `std::mem::forget` leaks it here too. It can be an
/// object of this library, of another one or of `neoc`. Of other values, the function gets nothing. It is what `Anything` of
/// `luau-vm` is.
///
/// A panic in the destructor of an object that is freed this way does not reach the script.
///
/// ```
/// use neoc_module::{Anything, Module};
///
/// neoc_module::export!(|| Module::new().function("drop", |_: Anything| {}));
/// # assert!(!neoc_module_v2().is_null());
/// ```
///
/// It takes an object for itself, so a function on another thread cannot have it:
///
/// ```compile_fail
/// use neoc_module::{Anything, Module};
///
/// Module::new().function_on_thread("drop", |_: Anything| {});
/// ```
///
/// Nor can a function of an [`Either`](crate::Either):
///
/// ```compile_fail
/// use neoc_module::{Anything, Either, Module};
///
/// Module::new().function("drop", Either(|_: Anything| 1.0, |_: Anything| 1.0));
/// ```
///
/// As with an [`Object`](crate::Object) that a function takes, it cannot have an argument beside it that the library can
/// refuse, such as an `Option`:
///
/// ```compile_fail
/// use neoc_module::{Anything, Module};
///
/// Module::new().function("drop", |_: Anything, _: Option<u32>| {});
/// ```
///
/// Like a `&str` argument, it is only there for the call, so no object can keep one:
///
/// ```compile_fail
/// use neoc_module::{Anything, Module, Object, ScriptObject};
///
/// struct Wrapped(Anything<'static>);
/// impl ScriptObject for Wrapped {
///     const NAME: &'static str = "Wrapped";
/// }
/// fn wrap(value: Anything<'_>) -> Object<Wrapped> {
///     Object::new(Wrapped(value))
/// }
///
/// Module::new().function("wrap", wrap);
/// ```
pub struct Anything<'call>(
    /// Where to say that it was dropped, if it is an object.
    Option<&'call Cell<u32>>,
);

impl Drop for Anything<'_> {
    fn drop(&mut self) {
        if let Some(is_dropped) = self.0 {
            is_dropped.set(1);
        }
    }
}

impl Sealed for Anything<'_> {}

impl Argument for Anything<'_> {
    type During<'call> = Anything<'call>;
    const KIND: u32 = kind::ANYTHING;

    fn fits_data(_: &interface::Data) -> bool {
        false
    }

    unsafe fn read_data<'call>(_: &interface::Data) -> Result<Anything<'call>, String> {
        unreachable!("an `Either` cannot have it, so it is never plain data")
    }

    #[inline]
    unsafe fn read<'call>(payload: &Payload) -> Result<Anything<'call>, String> {
        // SAFETY: as above, so this is null or points to a `u32` for the call, which only this thread uses meanwhile. A `Cell` is a
        // `u32` in all but its type.
        let is_dropped = unsafe { payload.is_dropped.cast::<Cell<u32>>().as_ref() };
        Ok(Anything(is_dropped))
    }
}

/// What an item holds, with its order, equality and hash. `luau-vm` has its items in this too, so that a map in a library behaves as
/// one that is built in. Each side says how it has an integer and a text, so comparing copies nothing.
#[doc(hidden)]
#[derive(Clone)]
pub enum Scalar<I, T> {
    Boolean(bool),
    Number(f64),
    Integer(I),
    Text(T),
}

/// A `u64` or an `i64`.
#[doc(hidden)]
pub trait Whole: Copy {
    fn value(self) -> i128;
}

impl<I, T> Scalar<I, T> {
    /// Where the kind is in the order. Numbers and integers are ordered together.
    fn rank(&self) -> u8 {
        match self {
            Self::Boolean(_) => 0,
            Self::Number(_) | Self::Integer(_) => 1,
            Self::Text(_) => 2,
        }
    }
}

impl<I: Whole, T: Deref<Target: AsRef<[u8]>>> Ord for Scalar<I, T> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Boolean(a), Self::Boolean(b)) => a.cmp(b),
            (Self::Number(a), Self::Number(b)) => compare_numbers(*a, *b),
            (Self::Integer(a), Self::Integer(b)) => a.value().cmp(&b.value()),
            (Self::Number(a), Self::Integer(b)) => compare_with_integer(*a, b.value()),
            (Self::Integer(a), Self::Number(b)) => compare_with_integer(*b, a.value()).reverse(),
            (Self::Text(a), Self::Text(b)) => (**a).as_ref().cmp((**b).as_ref()),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

#[inline]
fn compare_numbers(a: f64, b: f64) -> Ordering {
    // Only with NaN they have no order.
    a.partial_cmp(&b)
        .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
}

/// By the exact values: as an `f64`, a large integer would become another one.
#[inline]
fn compare_with_integer(number: f64, integer: i128) -> Ordering {
    match whole(number.trunc()) {
        // The integer ends where the fraction of the number begins.
        Some(whole) => whole
            .cmp(&integer)
            .then_with(|| compare_numbers(number.fract(), 0.0)),
        // It is beyond every integer, or NaN.
        None if number < 0.0 => Ordering::Less,
        None => Ordering::Greater,
    }
}

/// The whole number that this is, if it is one.
#[doc(hidden)]
#[inline]
pub fn whole(number: f64) -> Option<i128> {
    /// 2^127. An `i128` holds every whole number below it.
    const LIMIT: f64 = -(i128::MIN as f64);
    (number.trunc() == number && number.abs() < LIMIT).then_some(number as i128)
}

impl<I: Whole, T: Deref<Target: AsRef<[u8]>>> PartialOrd for Scalar<I, T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<I: Whole, T: Deref<Target: AsRef<[u8]>>> PartialEq for Scalar<I, T> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl<I: Whole, T: Deref<Target: AsRef<[u8]>>> Eq for Scalar<I, T> {}

impl<I: Whole, T: Deref<Target: AsRef<[u8]>>> Hash for Scalar<I, T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.rank().hash(state);
        match self {
            Self::Boolean(boolean) => boolean.hash(state),
            Self::Integer(integer) => integer.value().hash(state),
            Self::Number(number) => match whole(*number) {
                // An integer with this value is equal.
                Some(whole) => whole.hash(state),
                // There are many NaN.
                None if number.is_nan() => f64::NAN.to_bits().hash(state),
                None => number.to_bits().hash(state),
            },
            Self::Text(text) => (**text).as_ref().hash(state),
        }
    }
}

impl Item {
    /// Copies it.
    ///
    /// # Safety
    /// It must come from `neoc` as the interface says, and be there during the call.
    unsafe fn from_interface(data: &interface::Data) -> Self {
        let payload = &data.payload;
        // SAFETY: as above. The kind says which field it is.
        Self(unsafe {
            match data.kind {
                kind::BOOL => Held::Boolean(payload.unsigned != 0),
                kind::F64 => Held::Number(payload.number),
                kind::U64 => Held::Integer(Integer::U64(payload.unsigned)),
                kind::I64 => Held::Integer(Integer::I64(payload.signed)),
                kind::TEXT | kind::BYTES => Held::Text(shared(payload.text.items())),
                _ => unreachable!("`neoc` passes no other item"),
            }
        })
    }

    /// The same as the interface has it. A text points into this.
    fn to_interface(&self) -> interface::Data {
        let (kind, payload) = match &self.0 {
            Held::Boolean(boolean) => {
                let unsigned = (*boolean).into();
                (kind::BOOL, Payload { unsigned })
            }
            Held::Number(number) => (kind::F64, Payload { number: *number }),
            Held::Integer(Integer::U64(unsigned)) => (
                kind::U64,
                Payload {
                    unsigned: *unsigned,
                },
            ),
            Held::Integer(Integer::I64(signed)) => (kind::I64, Payload { signed: *signed }),
            Held::Text(text) => {
                // A script sees no difference, and C that reads it might.
                let is_text = str::from_utf8(text).is_ok();
                let kind = if is_text { kind::TEXT } else { kind::BYTES };
                let text = List::new(text);
                (kind, Payload { text })
            }
        };
        interface::Data { kind, payload }
    }
}

impl Sealed for Item {}
impl Sealed for Key {}
impl Single for Item {}

/// Plain data is no way to an item, and an [`Either`](crate::Either) that would take one like that does not compile.
macro_rules! never_in_data {
    () => {
        fn fits_data(_: &interface::Data) -> bool {
            false
        }

        unsafe fn read_data<'call>(_: &interface::Data) -> Result<Self::During<'call>, String> {
            unreachable!("no item is read from plain data")
        }
    };
}

impl Argument for Item {
    type During<'call> = Self;
    const KIND: u32 = kind::ITEM;

    never_in_data!();

    unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
        // SAFETY: as above, so this is the payload of an item.
        Ok(unsafe { Self::from_interface(&*payload.data) })
    }
}

impl Argument for Key {
    type During<'call> = Self;
    const KIND: u32 = kind::KEY;

    never_in_data!();

    unsafe fn read<'call>(payload: &Payload) -> Result<Self::During<'call>, String> {
        // SAFETY: as above, so this is the payload of an item. `neoc` has refused NaN.
        Ok(Self(unsafe { Item::from_interface(&*payload.data) }))
    }
}

/// The result points to the data, and the data into the item for a text. Both stay until `neoc` frees the result.
fn give(kind: u32, item: Option<Item>) -> Returned {
    let data = item.as_ref().map_or(
        interface::Data {
            kind: kind::NOTHING,
            payload: Payload { unsigned: 0 },
        },
        Item::to_interface,
    );
    // Moving an item does not move its text.
    owned(kind, (data, item), |(data, _)| Payload { data })
}

impl Value for Item {
    type During<'call> = Self;
    const KIND: u32 = kind::ITEM;

    fn give(value: Self) -> Returned {
        give(<Self as Value>::KIND, Some(value))
    }
}

impl Value for Option<Item> {
    type During<'call> = Self;
    const KIND: u32 = kind::OPTIONAL_ITEM;

    fn give(value: Self) -> Returned {
        give(<Self as Value>::KIND, value)
    }
}

#[cfg(test)]
mod tests {
    use std::hash::DefaultHasher;

    use super::*;

    fn text(text: &[u8]) -> Held {
        Held::Text(shared(text))
    }

    /// In the order of items. Those in one group are equal.
    fn groups() -> Vec<Vec<Item>> {
        use Scalar::{Boolean, Number};
        const U64: fn(u64) -> Held = |value| Held::Integer(Integer::U64(value));
        const I64: fn(i64) -> Held = |value| Held::Integer(Integer::I64(value));
        const TWO_TO_53: u64 = 1 << 53;
        let groups = vec![
            vec![Boolean(false)],
            vec![Boolean(true)],
            vec![Number(f64::NEG_INFINITY)],
            vec![Number(-1e300)],
            // -2^63, as both.
            vec![I64(i64::MIN), Number(-9223372036854775808.0)],
            vec![I64(-(TWO_TO_53 as i64) - 1)],
            vec![Number(-2.5)],
            vec![I64(-2), Number(-2.0)],
            vec![Number(-0.5)],
            vec![Number(0.0), Number(-0.0), U64(0), I64(0)],
            vec![Number(0.5)],
            vec![Number(5.0), U64(5), I64(5)],
            // An `f64` has no 2^53 + 1, so it is not the number next to it.
            vec![Number(TWO_TO_53 as f64), U64(TWO_TO_53)],
            vec![U64(TWO_TO_53 + 1), I64(TWO_TO_53 as i64 + 1)],
            vec![Number((TWO_TO_53 + 2) as f64), U64(TWO_TO_53 + 2)],
            vec![I64(i64::MAX)],
            vec![Number(9223372036854775808.0), U64(1 << 63)],
            vec![U64(u64::MAX)],
            vec![Number(18446744073709551616.0)],
            vec![Number(1e300)],
            vec![Number(f64::INFINITY)],
            vec![Number(f64::NAN), Number(-f64::NAN)],
            vec![text(b"")],
            vec![text(b"\0")],
            vec![text(b"a")],
            vec![text(b"a\0")],
            vec![text(b"b")],
            vec![text(b"\xff")],
        ];
        groups
            .into_iter()
            .map(|group| group.into_iter().map(Item).collect())
            .collect()
    }

    fn hash(item: &Item) -> u64 {
        let mut hasher = DefaultHasher::new();
        item.hash(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn items_can_be_among_several_results_and_each_is_freed() {
        type Pair = (Item, Option<Item>);
        assert_eq!(
            <(Item, Item) as Value>::KIND,
            kind::several(&[kind::ITEM, kind::ITEM], false)
        );
        assert_eq!(
            <Option<Pair> as Value>::KIND,
            kind::several(&[kind::ITEM, kind::OPTIONAL_ITEM], true)
        );
        let shared = Arc::new(b"pears".to_vec());
        let item = || Item(Held::Text(shared.clone()));
        let returned = <Option<Pair> as Value>::give(Some((item(), Some(item()))));
        assert_eq!(Arc::strong_count(&shared), 3);
        // SAFETY: the kind says which field it is, and both stay until `free`.
        unsafe {
            for place in 0..2 {
                let data = &*(*returned.payload.several.add(place)).data;
                assert_eq!(data.kind, kind::TEXT);
                assert_eq!(data.payload.text.items(), b"pears");
            }
            returned.free.expect("it owns the items")(returned.owner);
        }
        assert_eq!(Arc::strong_count(&shared), 1);
        assert_eq!(<Option<Pair> as Value>::give(None).kind, kind::NOTHING);
    }

    #[test]
    fn order_equality_and_hash_agree() {
        let groups = groups();
        let all = || {
            let items = groups.iter().enumerate();
            items.flat_map(|(place, group)| group.iter().map(move |item| (place, item)))
        };
        for (place, one) in all() {
            for (other_place, other) in all() {
                let expected = place.cmp(&other_place);
                assert!(one.cmp(other) == expected, "{place} with {other_place}");
                assert!(
                    (one == other) == expected.is_eq(),
                    "{place} with {other_place}"
                );
                if expected.is_eq() {
                    assert_eq!(hash(one), hash(other), "{place}");
                }
            }
        }
    }
}
