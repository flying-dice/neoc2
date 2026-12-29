//! An ordinary crate that knows nothing of neoc. `module-bindgen` makes bindings and a native module of it, which
//! `orchard-native` has, and a test there compares the two. So this has a function for each thing that a native module
//! can carry, and for each that it cannot.

use std::{error::Error, fmt, num::ParseIntError};

/// The smaller of two, as `std::cmp::min`. Of what a script can choose, only texts have an order.
pub fn smaller<T: Ord>(one: T, other: T) -> T {
    std::cmp::min(one, other)
}

/// The larger of two, as `std::cmp::max`.
pub fn larger<T: Ord>(one: T, other: T) -> T {
    std::cmp::max(one, other)
}

pub fn greeting(name: &str) -> String {
    format!("Hello, {name}!")
}

/// A part of the argument, so Rust borrows it.
pub fn first_word(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or_default()
}

pub fn head(bytes: &[u8], count: usize) -> &[u8] {
    &bytes[..count.min(bytes.len())]
}

pub fn reversed(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().rev().copied().collect()
}

pub fn double(number: f64) -> f64 {
    number * 2.0
}

pub fn next_u8(number: u8) -> u8 {
    number.wrapping_add(1)
}

pub fn next_u16(number: u16) -> u16 {
    number.wrapping_add(1)
}

pub fn next_u32(number: u32) -> u32 {
    number.wrapping_add(1)
}

pub fn next_u64(number: u64) -> u64 {
    number.wrapping_add(1)
}

pub fn next_usize(number: usize) -> usize {
    number.wrapping_add(1)
}

pub fn next_i8(number: i8) -> i8 {
    number.wrapping_add(1)
}

pub fn next_i16(number: i16) -> i16 {
    number.wrapping_add(1)
}

pub fn next_i32(number: i32) -> i32 {
    number.wrapping_add(1)
}

pub fn next_i64(number: i64) -> i64 {
    number.wrapping_add(1)
}

pub fn next_isize(number: isize) -> isize {
    number.wrapping_add(1)
}

/// More than a number of a script can say exactly.
pub fn most_seeds() -> u64 {
    u64::MAX
}

pub fn deepest_root() -> i64 {
    i64::MIN
}

pub fn is_ripe(days: u32) -> bool {
    days > 100
}

pub fn rest() {}

pub fn variety(name: &str) -> Option<String> {
    (!name.is_empty()).then(|| name.to_uppercase())
}

pub fn stem(name: &str) -> Option<&str> {
    name.strip_suffix("s")
}

pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// Luau has this name as a keyword.
pub fn end() -> &'static str {
    "the end"
}

/// Fails with an error that says its kind.
pub fn count_trees(text: &str) -> Result<u32, ParseIntError> {
    text.parse()
}

/// Fails with an error without a kind.
pub fn weigh(grams: f64) -> Result<f64, Rotten> {
    if grams > 0.0 { Ok(grams) } else { Err(Rotten) }
}

#[derive(Debug)]
pub struct Rotten;

impl fmt::Display for Rotten {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the fruit is rotten")
    }
}

impl Error for Rotten {}

pub fn bruise(fruit: &str) -> u32 {
    panic!("bruised {fruit}")
}

pub mod cellar {
    pub fn jars() -> u32 {
        12
    }

    pub mod shelf {
        pub fn label(fruit: &str) -> String {
            format!("{fruit} jam")
        }
    }
}

/// A function and a module with one name.
pub fn shed() -> u32 {
    1
}

pub mod shed {
    pub fn tools() -> u32 {
        3
    }
}

/// An object, which a script holds.
#[derive(Default)]
pub struct Basket(Vec<String>);

impl Basket {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn put(&mut self, fruit: &str) {
        self.0.push(fruit.to_owned());
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }
}

/// The script chooses the type, so there are two signatures.
pub fn describe(value: impl ToString) -> String {
    value.to_string()
}

pub fn halves(text: &str) -> (&str, &str) {
    text.split_at(text.len() / 2)
}

pub fn days_left(days: u32) -> Option<u32> {
    100_u32.checked_sub(days)
}

pub fn joined(words: Vec<&str>) -> String {
    words.join(" ")
}

pub async fn ripen(days: u32) -> u32 {
    days + 1
}
