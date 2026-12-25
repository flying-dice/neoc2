//! The native module that the tests load.

use std::fmt;

use neoc_module::{ErrorCode, Module};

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

neoc_module::export!(|| {
    let numbers = Module::new()
        .function("add", |a: f64, b: f64| a + b)
        .function("largest", || u64::MAX)
        .function("same", |number: i64| number)
        .function("position", |position: usize| position);
    Module::new()
        .function("count", || 3)
        .function("copies", |text: &str, count: u8| text.repeat(count.into()))
        .function("first_word", first_word)
        .function("sell", sell)
        .function("broken", broken)
        .module("numbers", numbers)
});
