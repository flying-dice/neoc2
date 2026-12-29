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

/// The script chooses the type, and gets one back.
pub fn same<T>(value: T) -> T {
    value
}

/// Two signatures, which both can fail.
pub fn plant(seeds: impl ToString) -> Result<u32, ParseIntError> {
    seeds.to_string().parse()
}

/// Two signatures that also take what can be left out.
pub fn priced(price: impl ToString, unit: Option<&str>) -> String {
    format!("{} {}", price.to_string(), unit.unwrap_or("each"))
}

/// Fails with an optional whole number as its result, and takes one.
pub fn digits(text: &str, radix: Option<u32>) -> Result<Option<u32>, ParseIntError> {
    let radix = radix.unwrap_or(10).clamp(2, 36);
    (!text.is_empty())
        .then(|| u32::from_str_radix(text, radix))
        .transpose()
}

pub fn sorted_by(
    weight: Option<f64>,
    descending: Option<bool>,
    name: Option<&str>,
    mark: Option<&[u8]>,
) -> String {
    format!("{weight:?} {descending:?} {name:?} {mark:?}")
}

pub fn small(one: Option<u8>, two: Option<u16>, three: Option<i8>, four: Option<i16>) -> String {
    format!("{one:?} {two:?} {three:?} {four:?}")
}

pub fn lower(number: Option<i32>) -> Option<i32> {
    number.map(|number| number.saturating_sub(1))
}

pub fn further(position: Option<usize>) -> Option<usize> {
    position.map(|position| position.saturating_add(1))
}

pub fn back(offset: Option<isize>) -> Option<isize> {
    offset.map(|offset| offset.saturating_sub(1))
}

pub fn packed(parts: Vec<&[u8]>) -> Vec<u8> {
    parts.concat()
}

pub fn labels(names: Option<Vec<&str>>, marks: Option<Vec<&[u8]>>) -> Option<Vec<String>> {
    let marks = marks.map_or(0, |marks| marks.len());
    names.map(|names| names.iter().map(|name| format!("{name} {marks}")).collect())
}

pub fn lines(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    let lines = bytes.split(|&byte| byte == b'\n').map(<[u8]>::to_vec);
    (!bytes.is_empty()).then(|| lines.collect())
}

pub fn tail(bytes: &[u8]) -> Option<&[u8]> {
    bytes.split_first().map(|(_, tail)| tail)
}

pub fn stamp(text: &str) -> Option<Vec<u8>> {
    (!text.is_empty()).then(|| text.as_bytes().to_vec())
}

/// A 64-bit integer that can be missing, which plain data cannot carry.
pub fn seconds(days: u32) -> Option<u64> {
    (days > 0).then(|| u64::from(days) * 86_400)
}

/// Only Windows has this.
#[cfg(windows)]
pub fn drive_of(path: &str) -> Option<String> {
    path.split_once(':').map(|(drive, _)| drive.to_uppercase())
}

/// Only Linux and macOS have this.
#[cfg(unix)]
pub fn graft(twig: &str) -> String {
    format!("{twig}, grafted")
}

/// Windows has another signature.
#[cfg(not(windows))]
pub fn store(jars: u32) -> u32 {
    jars.wrapping_add(1)
}

/// Windows has another signature.
#[cfg(windows)]
pub fn store(shelf: &str) -> String {
    format!("stored on {shelf}")
}

/// A table with a function that only Linux has.
pub mod pond {
    #[cfg(target_os = "linux")]
    pub fn frogs() -> u32 {
        7
    }
}
