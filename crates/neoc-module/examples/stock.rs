//! A list of prices by item, as the package publishing guide says: a map in which the script chooses what the items and prices are.

use std::collections::{BTreeMap, btree_map};

use neoc_module::{CountingAllocator, Item, Key, Methods, Module, Object, ScriptObject};

/// So that forgotten maps with much in them are collected in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Prices(BTreeMap<Item, Item>);

/// A loop gets the items, in their order.
impl<'a> IntoIterator for &'a Prices {
    type Item = &'a Item;
    type IntoIter = btree_map::Keys<'a, Item, Item>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.keys()
    }
}

impl ScriptObject for Prices {
    const NAME: &'static str = "Prices";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("set", set)
            .add("get", get)
            .add("remove", remove)
            .add("count", count)
            .iterable(Item::clone)
    }
}

fn open() -> Object<Prices> {
    Object::new(Prices(BTreeMap::new()))
}

/// Returns the price that the item had.
fn set(prices: &mut Prices, item: Key, price: Item) -> Option<Item> {
    // So that a script gets an error where Rust would end the program without memory.
    neoc_module::room_for_parts();
    prices.0.insert(item.0, price)
}

fn get(prices: &Prices, item: Key) -> Option<Item> {
    prices.0.get(&item.0).cloned()
}

fn remove(prices: &mut Prices, item: Key) -> Option<Item> {
    prices.0.remove(&item.0)
}

fn count(prices: &Prices) -> u64 {
    prices.0.len() as u64
}

neoc_module::export!(|| Module::new().function("open", open));
