//! What scripts put into a container of Rust, such as a map.

use std::{any::Any, ffi::c_int, marker::PhantomData, rc::Rc};

use neoc_module::{Scalar, Whole};

use crate::{
    integer::Integer,
    object::{self, Object, Taker},
    state::{NO_MEMORY, Returned, State},
    typed::{Argument, Value, copied},
};
use neoc_module::has_room;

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
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item(Held);

/// The order of these is in `neoc-module`, so that the items of a native module have it too. A text is shared, so that a copy for the
/// script does not copy it twice. A `Vec`, because an `Rc<[u8]>` ends the program if there is too little memory for a long text.
/// [`shared`] makes it.
type Held = Scalar<Integer, Rc<Vec<u8>>>;

impl Whole for Integer {
    fn value(self) -> i128 {
        Integer::value(self)
    }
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

/// What can become an [`Item`], before the text is copied.
pub(crate) enum Passed<'a> {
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

    /// Raises an error in the script if the argument cannot be an item. Native modules get their items by this too.
    pub(crate) fn expect(state: &'a State<'_>, argument: c_int) -> Self {
        Self::find(state, argument)
            .unwrap_or_else(|| state.refuse_type(argument, c"boolean, number, string, u64 or i64"))
    }
}

/// For a [`Key`], of a native module too.
pub(crate) fn refuse_nan(state: &State<'_>, argument: c_int) -> ! {
    state.refuse(argument, "NaN cannot be compared")
}

impl Item {
    fn read(state: &State<'_>, argument: c_int) -> Self {
        Self(match Passed::expect(state, argument) {
            Passed::Number(number) => Held::Number(number),
            Passed::Text(text) => Held::Text(shared(state, text)),
            Passed::Boolean(boolean) => Held::Boolean(boolean),
            Passed::Integer(integer) => Held::Integer(integer),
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
        if matches!(item.0, Held::Number(number) if number.is_nan()) {
            refuse_nan(state, argument)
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
            Held::Boolean(boolean) => state.return_boolean(boolean),
            Held::Number(number) => state.return_number(number),
            Held::Integer(integer) => state.return_integer(integer),
            Held::Text(text) => state.return_text(&text),
        }
    }
}
