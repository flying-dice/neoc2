//! The native module that the tests load.

use std::fmt;

use neoc_module::{ErrorCode, Module, Object};

struct SoldOut;

impl fmt::Display for SoldOut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("there are no pears")
    }
}

impl ErrorCode for SoldOut {
    fn code(&self) -> &str {
        "sold_out"
    }
}

fn first_word(text: &str) -> &str {
    text.split(' ').next().unwrap_or_default()
}

fn sell(count: u32) -> Result<u32, SoldOut> {
    3_u32.checked_sub(count).ok_or(SoldOut)
}

fn broken() {
    panic!("a bug");
}

struct Basket(Vec<String>);

fn basket() -> Object<Basket> {
    Object::new(Basket(Vec::new()))
}

fn put(basket: &mut Basket, fruit: &str) {
    basket.0.push(fruit.to_owned());
}

fn count(basket: &Basket) -> usize {
    basket.0.len()
}

fn pour(from: &mut Basket, to: &mut Basket) {
    to.0.append(&mut from.0);
}

fn empty(basket: Object<Basket>) -> Vec<String> {
    basket.into_inner().0
}

neoc_module::export!(|| {
    let numbers = Module::new()
        .function("largest", || u64::MAX)
        .function("position", |position: usize| position);
    let methods = Module::new()
        .function("put", put)
        .function("count", count)
        .function("pour", pour)
        .function("empty", empty);
    Module::new()
        .function("count", || 3)
        .function("copies", |text: &str, count: u8| text.repeat(count.into()))
        .function("first_word", first_word)
        .function("sell", sell)
        .function("broken", broken)
        .function("basket", basket)
        .object::<Basket>("Basket", methods)
        .module("numbers", numbers)
});
