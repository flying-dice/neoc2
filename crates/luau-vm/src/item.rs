//! What scripts put into a container of Rust, such as a map.

use std::{
    any::Any,
    cmp::Ordering,
    ffi::c_int,
    hash::{Hash, Hasher},
    marker::PhantomData,
    rc::Rc,
};

use crate::{
    integer::{Integer, whole},
    object::{self, Object, Taker},
    room::has_room,
    state::{NO_MEMORY, Returned, State},
    typed::{Argument, Value, copied},
};

/// A boolean, a number, a text or a 64-bit integer from a script. A module is compiled before anybody has written a
/// script, so this stands for whichever of these the script chooses, as in `BTreeMap<Item, Item>`. It cannot be a table,
/// a function, an [`Object`] or `nil`.
///
/// Items have one order: booleans, numbers, texts by their bytes. Numbers and integers are ordered together by their
/// exact value, and equal ones are one item: `5` is `5`, whatever its type, and `-0` is `0`. NaN comes after all other
/// numbers, and equals itself. A function that compares what it takes should take a [`Key`], which refuses NaN.
///
/// ```
/// use luau_vm::{Item, Key, Object, Vm};
/// use std::collections::BTreeMap;
///
/// type Map = BTreeMap<Item, Item>;
///
/// let mut vm = Vm::new()?;
/// vm.offer(c"map", || Object::new(Map::new()))?;
/// vm.offer(c"insert", |map: &mut Map, key: Key, value: Item| map.insert(key.0, value))?;
/// vm.offer(c"get", |map: &Map, key: Key| map.get(&key.0).cloned())?;
/// vm.run(c"=example", br#"
///     local stock = map()
///     assert(insert(stock, "pears", 3) == nil)
///     assert(insert(stock, "pears", 5) == 3)
///     assert(get(stock, "pears") == 5)
/// "#)?;
/// # Ok::<(), luau_vm::Error>(())
/// ```
#[derive(Clone)]
pub struct Item(Scalar);

/// [`Item::rank`] says in which order the kinds are. Numbers and integers are ordered together.
#[derive(Clone)]
enum Scalar {
    Boolean(bool),
    Number(f64),
    Integer(Integer),
    /// Shared, so that a copy for the script does not copy the text twice. A `Vec`, because an `Rc<[u8]>` ends the program if
    /// there is too little memory for a long text. [`shared`] makes it.
    Text(Rc<Vec<u8>>),
}

/// `Rc::new` ends the program without memory for the counts and the `Vec`, and in stable Rust nothing else makes an `Rc`. So this
/// asks for room first.
fn shared(state: &State<'_>, text: &[u8]) -> Rc<Vec<u8>> {
    let text = copied(text).or_raise(state);
    if !has_room(size_of::<Vec<u8>>() + 2 * size_of::<usize>()) {
        state.raise(NO_MEMORY);
    }
    Rc::new(text)
}

/// An [`Item`] that a function compares with others. A script that passes NaN gets an error, as with a key of a Luau
/// table.
pub struct Key(pub Item);

/// Any value of a script, for a function that does nothing with it but take it, such as Rust's `drop`. An object is
/// gone for the script. Of others, the function gets nothing.
///
/// Like a `&str` argument, it is only there for the call, so no object can keep one. Otherwise a script could put one into another
/// without an end, and to drop them all would need more stack than there is:
///
/// ```compile_fail
/// # let mut vm = luau_vm::Vm::new().unwrap();
/// fn wrap(value: luau_vm::Anything<'_>) -> luau_vm::Object<luau_vm::Anything<'_>> {
///     luau_vm::Object::new(value)
/// }
/// vm.offer(c"wrap", wrap);
/// ```
pub struct Anything<'call> {
    #[expect(dead_code, reason = "it is only there to be dropped")]
    object: Option<Object<Box<dyn Any>>>,
    during: PhantomData<&'call ()>,
}

impl Item {
    /// Where the kind is in the order.
    fn rank(&self) -> u8 {
        match self.0 {
            Scalar::Boolean(_) => 0,
            Scalar::Number(_) | Scalar::Integer(_) => 1,
            Scalar::Text(_) => 2,
        }
    }

    fn is_nan(&self) -> bool {
        matches!(self.0, Scalar::Number(number) if number.is_nan())
    }
}

impl Ord for Item {
    fn cmp(&self, other: &Self) -> Ordering {
        match (&self.0, &other.0) {
            (Scalar::Boolean(a), Scalar::Boolean(b)) => a.cmp(b),
            (Scalar::Number(a), Scalar::Number(b)) => compare_numbers(*a, *b),
            (Scalar::Integer(a), Scalar::Integer(b)) => a.value().cmp(&b.value()),
            (Scalar::Number(a), Scalar::Integer(b)) => compare_with_integer(*a, b.value()),
            (Scalar::Integer(a), Scalar::Number(b)) => {
                compare_with_integer(*b, a.value()).reverse()
            }
            (Scalar::Text(a), Scalar::Text(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

fn compare_numbers(a: f64, b: f64) -> Ordering {
    // Only with NaN they have no order.
    a.partial_cmp(&b)
        .unwrap_or_else(|| a.is_nan().cmp(&b.is_nan()))
}

/// By the exact values: as an `f64`, a large integer would become another one.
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

impl PartialOrd for Item {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Item {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Item {}

impl Hash for Item {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.rank().hash(state);
        match &self.0 {
            Scalar::Boolean(boolean) => boolean.hash(state),
            Scalar::Integer(integer) => integer.value().hash(state),
            Scalar::Number(number) => match whole(*number) {
                // An integer with this value is equal.
                Some(whole) => whole.hash(state),
                // There are many NaN.
                None if number.is_nan() => f64::NAN.to_bits().hash(state),
                None => number.to_bits().hash(state),
            },
            Scalar::Text(text) => text.hash(state),
        }
    }
}

/// What can become an [`Item`], before the text is copied.
enum Passed<'a> {
    Number(f64),
    Text(&'a [u8]),
    Boolean(bool),
    Integer(Integer),
}

impl<'a> Passed<'a> {
    fn find(state: &'a State<'_>, argument: c_int) -> Option<Self> {
        if let Some(number) = state.number_only(argument) {
            Some(Self::Number(number))
        } else if state.is_text(argument) {
            Some(Self::Text(state.text(argument)))
        } else if state.is_boolean(argument) {
            Some(Self::Boolean(state.boolean(argument)))
        } else {
            state.integer(argument).map(Self::Integer)
        }
    }
}

impl Item {
    fn read(state: &State<'_>, argument: c_int) -> Self {
        Self(match Passed::find(state, argument) {
            Some(Passed::Number(number)) => Scalar::Number(number),
            Some(Passed::Text(text)) => Scalar::Text(shared(state, text)),
            Some(Passed::Boolean(boolean)) => Scalar::Boolean(boolean),
            Some(Passed::Integer(integer)) => Scalar::Integer(integer),
            None => state.refuse_type(argument, c"boolean, number, string, u64 or i64"),
        })
    }
}

impl Argument for Item {
    type During<'call> = Self;
    /// `None` once it was lent.
    type Held<'state> = Option<Self>;

    fn fits(state: &State<'_>, argument: c_int) -> bool {
        Passed::find(state, argument).is_some()
    }

    fn hold(state: &State<'_>, argument: c_int) -> Option<Self> {
        Some(Self::read(state, argument))
    }

    fn lend(held: &mut Option<Self>) -> Self {
        held.take().expect("an argument is lent once")
    }
}

impl Argument for Key {
    type During<'call> = Self;
    type Held<'state> = Option<Item>;

    fn fits(state: &State<'_>, argument: c_int) -> bool {
        Item::fits(state, argument)
    }

    fn hold(state: &State<'_>, argument: c_int) -> Option<Item> {
        let item = Item::read(state, argument);
        if item.is_nan() {
            state.refuse(argument, "NaN cannot be compared")
        }
        Some(item)
    }

    fn lend(held: &mut Option<Item>) -> Self {
        Self(Item::lend(held))
    }
}

impl Argument for Anything<'_> {
    type During<'call> = Anything<'call>;
    type Held<'state> = Option<Box<dyn Taker + 'state>>;

    fn fits(_: &State<'_>, _: c_int) -> bool {
        true
    }

    fn hold<'state>(state: &State<'state>, argument: c_int) -> Self::Held<'state> {
        state.check_any(argument);
        object::hold_any(state, argument)
    }

    fn lend<'call>(held: &'call mut Self::Held<'_>) -> Anything<'call> {
        Anything {
            object: held.as_mut().map(|taker| Object::new(taker.take_boxed())),
            during: PhantomData,
        }
    }
}

impl Value for Item {
    type During<'call> = Self;
    const NEEDS_INTEGER_TYPES: bool = true;

    fn give(value: Self, state: State<'_>) -> Returned<'_> {
        match value.0 {
            Scalar::Boolean(boolean) => state.return_boolean(boolean),
            Scalar::Number(number) => state.return_number(number),
            Scalar::Integer(integer) => state.return_integer(integer),
            Scalar::Text(text) => state.return_text(&text),
        }
    }
}
