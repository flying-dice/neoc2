//! The native module with objects that the tests load: shelves with fruit, which scripts open, hold and close.

use std::{
    fmt,
    sync::atomic::{AtomicU32, Ordering},
};

use neoc_module::{CountingAllocator, ErrorCode, Methods, Module, Object, ScriptObject};

/// So that forgotten shelves with much fruit are collected in time.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// How many shelves were freed, of all VMs.
static FREED: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Shelf {
    fruit: Vec<String>,
    /// Writes a line when it is freed.
    says_goodbye: bool,
    /// Panics when it is freed.
    is_fragile: bool,
}

impl Drop for Shelf {
    fn drop(&mut self) {
        FREED.fetch_add(1, Ordering::Relaxed);
        if self.says_goodbye {
            println!("goodbye");
        }
        if self.is_fragile {
            panic!("it broke");
        }
    }
}

struct StillFull;

impl fmt::Display for StillFull {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the shelf is still full")
    }
}

impl ErrorCode for StillFull {
    fn code(&self) -> &str {
        "still_full"
    }
}

impl ScriptObject for Shelf {
    const NAME: &'static str = "Shelf";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("put", Self::put)
            .add("count", Self::count)
            .add("pour", Self::pour)
            .add("copy", Self::copy)
            .add("close", close)
            .iterable(String::clone)
    }
}

impl Shelf {
    fn put(&mut self, fruit: &str) {
        self.fruit.push(fruit.to_owned());
    }

    fn count(&self) -> u32 {
        self.fruit.len() as u32
    }

    fn pour(&mut self, other: Object<Self>) {
        self.fruit.append(&mut other.into_inner().fruit);
    }

    /// Another shelf with the same fruit, or none for an empty one.
    fn copy(&self) -> Option<Object<Self>> {
        // Only made if there is fruit: a shelf counts when it is freed.
        (!self.fruit.is_empty()).then(|| {
            let mut shelf = Self::default();
            shelf.fruit.clone_from(&self.fruit);
            Object::new(shelf)
        })
    }
}

/// What a loop over a shelf goes through.
impl<'a> IntoIterator for &'a Shelf {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.fruit.iter()
    }
}

/// The shelf is gone also if it fails.
fn close(shelf: Object<Shelf>) -> Result<(), StillFull> {
    let is_empty = shelf.into_inner().fruit.is_empty();
    is_empty.then_some(()).ok_or(StillFull)
}

fn open() -> Object<Shelf> {
    Object::new(Shelf::default())
}

fn open_loud() -> Object<Shelf> {
    let mut shelf = Shelf::default();
    shelf.says_goodbye = true;
    Object::new(shelf)
}

fn open_fragile() -> Object<Shelf> {
    let mut shelf = Shelf::default();
    shelf.is_fragile = true;
    Object::new(shelf)
}

fn count_together(one: &Shelf, other: &Shelf) -> u32 {
    one.count() + other.count()
}

neoc_module::export!(|| {
    Module::new()
        .function("open", open)
        .function("open_loud", open_loud)
        .function("open_fragile", open_fragile)
        .function("count_together", count_together)
        .function("freed", || FREED.load(Ordering::Relaxed))
});
