//! An ordinary crate that knows nothing of neoc. `module-bindgen` makes bindings and a native module of it, which
//! `orchard-native` has, and a test there compares the two. So this has a function for each thing that a native module
//! can carry, and for each that it cannot.

#![allow(
    clippy::type_complexity,
    reason = "a test is about how the pairs are in each other"
)]

use std::{
    borrow::Borrow,
    cell::Cell,
    collections::{BTreeMap, btree_map},
    error::Error,
    fmt,
    marker::PhantomData,
    num::ParseIntError,
};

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

    /// Puts in what the other basket has.
    pub fn add_all(&mut self, other: &Basket) {
        self.0.extend_from_slice(&other.0);
    }

    /// A part of the basket, so Rust borrows it.
    pub fn top(&self) -> &str {
        self.0.last().map_or("", String::as_str)
    }

    /// Only Linux and macOS have this.
    #[cfg(unix)]
    pub fn shake(&mut self) -> usize {
        std::mem::take(&mut self.0).len()
    }

    /// Only Windows has this.
    #[cfg(windows)]
    pub fn lid(&self) -> usize {
        self.0.len() / 2
    }

    /// Takes the basket.
    pub fn into_fruits(self) -> Vec<String> {
        self.0
    }
}

/// Each entry is a single plain value.
impl<'a> IntoIterator for &'a Basket {
    type Item = &'a str;
    type IntoIter = std::iter::Map<std::slice::Iter<'a, String>, fn(&String) -> &str>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(String::as_str)
    }
}

/// A basket with one fruit, or an error for a rotten one.
pub fn packed(fruit: &str) -> Result<Basket, Rotten> {
    if fruit == "rotten" {
        return Err(Rotten);
    }
    let mut basket = Basket::new();
    basket.put(fruit);
    Ok(basket)
}

/// Two objects of different types, or neither for a rotten fruit: a basket with the fruit, and how ripe it is.
pub fn crated(fruit: &str, days: u32) -> Result<(Basket, Ripeness), Rotten> {
    Ok((packed(fruit)?, Ripeness::new(days)))
}

/// Gives a [`Tree`], which gives a seed again.
pub struct Seed(u32);

impl Seed {
    pub fn new() -> Self {
        Self(0)
    }

    pub fn generation(&self) -> u32 {
        self.0
    }

    pub fn sprout(self) -> Tree {
        Tree {
            generation: self.0 + 1,
            ripeness: Ripeness::new(0),
        }
    }
}

impl Default for Seed {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Tree {
    generation: u32,
    ripeness: Ripeness,
}

impl Tree {
    pub fn seed(&self) -> Seed {
        Seed(self.generation)
    }

    /// Of a type that Rust copies, so the script gets a copy.
    pub fn ripeness(&self) -> &Ripeness {
        &self.ripeness
    }
}

/// Rust copies it, so a function that takes it leaves it to the script.
#[derive(Clone, Copy)]
pub struct Ripeness(u32);

impl Ripeness {
    pub fn new(days: u32) -> Self {
        Self(days)
    }

    pub fn days(self) -> u32 {
        self.0
    }

    pub fn ripen(&mut self) {
        self.0 = self.0.saturating_add(1);
    }
}

/// An object without functions.
pub struct Stamp;

pub fn stamp() -> Stamp {
    Stamp
}

pub enum Season {
    Spring,
    Autumn,
}

impl Season {
    pub fn name(&self) -> &str {
        match self {
            Self::Spring => "spring",
            Self::Autumn => "autumn",
        }
    }
}

pub fn season(month: u8) -> Season {
    if month < 7 {
        Season::Spring
    } else {
        Season::Autumn
    }
}

/// An object that can be missing.
pub fn pick(fruit: &str) -> Option<Basket> {
    packed(fruit).ok()
}

/// Grows sprouts, which only a loop over it gives.
pub struct Bed(u32);

impl Bed {
    pub fn new(sprouts: u8) -> Self {
        Self(sprouts.into())
    }

    pub fn sow(&mut self) {
        self.0 = self.0.saturating_add(1);
    }
}

/// Each entry is an object, which Rust makes for it.
impl IntoIterator for &Bed {
    type Item = Sprout;
    type IntoIter = std::iter::Map<std::ops::Range<u32>, fn(u32) -> Sprout>;

    fn into_iter(self) -> Self::IntoIter {
        (0..self.0).map(Sprout)
    }
}

pub struct Sprout(u32);

impl Sprout {
    pub fn number(&self) -> u32 {
        self.0
    }
}

#[derive(Default)]
pub struct Harvest(Vec<Ripeness>);

impl Harvest {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, days: u32) {
        self.0.push(Ripeness::new(days));
    }

    /// An object that can be missing, which the harvest only lends.
    pub fn ripest(&self) -> Option<&Ripeness> {
        self.0.iter().max_by_key(|ripeness| ripeness.0)
    }
}

/// Each entry is an object, which Rust lends and copies.
impl<'a> IntoIterator for &'a Harvest {
    type Item = &'a Ripeness;
    type IntoIter = std::slice::Iter<'a, Ripeness>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Only an `Option` gives it.
pub struct Windfall(u32);

impl Windfall {
    pub fn days(&self) -> u32 {
        self.0
    }
}

pub fn windfall(days: u32) -> Option<Windfall> {
    (days > 0).then_some(Windfall(days))
}

#[derive(Default)]
pub struct Tags(Vec<String>);

impl Tags {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, tag: &str) {
        self.0.push(tag.to_owned());
    }
}

/// Each entry has two values.
impl<'a> IntoIterator for &'a Tags {
    type Item = (&'a str, usize);
    type IntoIter = std::iter::Map<std::slice::Iter<'a, String>, fn(&String) -> (&str, usize)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|tag| (tag, tag.len()))
    }
}

/// A type with a type parameter.
pub struct Stock<T>(Vec<T>);

impl<T> Stock<T> {
    pub fn empty() -> Self {
        Self(Vec::new())
    }

    pub fn size(&self) -> usize {
        self.0.len()
    }
}

/// A map of what its caller chooses, as Rust's `BTreeMap`.
pub struct Pantry<K, V>(BTreeMap<K, V>);

impl<K: Ord, V> Pantry<K, V> {
    pub fn new() -> Self {
        Self(BTreeMap::new())
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.0.insert(key, value)
    }

    /// Fails if there is something under the key already.
    pub fn claim(&mut self, key: K, value: V) -> Result<(), Claimed> {
        match self.0.entry(key) {
            btree_map::Entry::Occupied(_) => Err(Claimed),
            btree_map::Entry::Vacant(free) => {
                free.insert(value);
                Ok(())
            }
        }
    }

    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.0.get(key)
    }

    pub fn remove<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        self.0.remove(key)
    }

    pub fn has_value(&self, value: &V) -> bool
    where
        V: PartialEq,
    {
        self.0.values().any(|other| other == value)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The key and the value that come first.
    pub fn first(&self) -> Option<(&K, &V)> {
        self.0.first_key_value()
    }

    pub fn pop_first(&mut self) -> Option<(K, V)> {
        self.0.pop_first()
    }

    /// An object beside a number.
    pub fn counted(self) -> (Self, usize) {
        let count = self.0.len();
        (self, count)
    }

    /// What [`first`](Self::first) gives copies of, this takes, and the map is gone after it.
    pub fn into_first(self) -> Option<(K, V)> {
        self.0.into_iter().next()
    }

    /// What a script chooses in an `Option`, which a native module cannot take.
    pub fn set(&mut self, key: K, value: Option<V>) -> Option<V> {
        match value {
            Some(value) => self.0.insert(key, value),
            None => self.0.remove(&key),
        }
    }
}

impl<K: Ord, V> Default for Pantry<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

/// Each entry is a key and a value.
impl<'a, K, V> IntoIterator for &'a Pantry<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = btree_map::Iter<'a, K, V>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

#[derive(Debug)]
pub struct Claimed;

impl fmt::Display for Claimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("there is something under this key already")
    }
}

impl Error for Claimed {}

/// Takes any value of a script, and drops it.
pub fn weed<T>(_: T) {}

/// Takes any value of a script too, and never drops it.
pub fn preserve<T>(value: T) {
    std::mem::forget(value);
}

/// Any value beside another argument. Gives the depth below the one that it was buried at.
pub fn bury<T>(value: T, depth: u32) -> u32 {
    drop(value);
    depth.saturating_add(1)
}

thread_local! {
    /// How many stones this thread has dropped.
    static STONES_DROPPED: Cell<u32> = const { Cell::new(0) };
}

/// Counts when it is dropped, so that a script sees whether a function that takes any value has dropped or leaked it.
#[derive(Default)]
pub struct Stone;

impl Stone {
    pub fn new() -> Self {
        Self
    }

    /// How many stones this thread has dropped.
    pub fn dropped() -> u32 {
        STONES_DROPPED.get()
    }
}

impl Drop for Stone {
    fn drop(&mut self) {
        STONES_DROPPED.set(STONES_DROPPED.get().saturating_add(1));
    }
}

mod soil {
    pub struct Worm;
}

/// Of a type that the crate has no public name for.
pub fn worm() -> soil::Worm {
    soil::Worm
}

/// The script chooses the type, so there are two signatures.
pub fn describe(value: impl ToString) -> String {
    value.to_string()
}

/// Several results, of two kinds.
pub fn added(one: u32, other: u32) -> (u32, bool) {
    one.overflowing_add(other)
}

/// Two texts that can both be missing, parts of the argument.
pub fn key_and_value(line: &str) -> Option<(&str, &str)> {
    line.split_once('=')
}

/// Whole numbers of 64 bits that can be left out, and can be missing in the result.
pub fn doubled_u64(number: Option<u64>) -> Option<u64> {
    number.and_then(|number| number.checked_mul(2))
}

pub fn doubled_i64(number: Option<i64>) -> Option<i64> {
    number.and_then(|number| number.checked_mul(2))
}

/// For a function whose caller chooses a type, and which a native module has only one of the signatures of.
pub trait Measure {
    type Size;

    fn measure(self) -> Self::Size;
}

impl Measure for f64 {
    type Size = u32;

    fn measure(self) -> u32 {
        1
    }
}

/// Another number of results, so a native module cannot have it beside the other signature.
impl Measure for &str {
    type Size = ((u32, u32), u32);

    fn measure(self) -> ((u32, u32), u32) {
        ((1, 2), 3)
    }
}

pub fn measure<T: Measure>(value: T) -> T::Size {
    value.measure()
}

/// Four results from a pair of pairs: parts of the argument, and values of their own.
pub fn sorted_fruit(fruit: &str) -> ((&str, String), (bool, Vec<String>)) {
    let words = fruit.split_whitespace().map(str::to_owned).collect();
    ((fruit, fruit.to_uppercase()), (fruit.is_empty(), words))
}

/// Pairs in a pair that can be missing together, with a value that can be missing by itself.
pub fn surveyed(row: &str) -> Option<((&str, u64), (Option<i64>, &[u8]))> {
    let (name, count) = row.split_once(' ')?;
    let trees = count.parse().unwrap_or(u64::MAX);
    Some(((name, trees), (count.parse().ok(), row.as_bytes())))
}

/// As many results as a script can get.
pub fn inventory(
    crates: u32,
) -> (
    ((u32, &'static str), (f64, bool)),
    ((Vec<u8>, Vec<String>), (Option<u64>, i64)),
) {
    let full = crates > 0;
    (
        ((crates, "crates"), (f64::from(crates) / 2.0, full)),
        (
            (vec![0, 255], vec!["pear".to_owned()]),
            (full.then(|| u64::from(crates)), i64::MIN),
        ),
    )
}

/// A pair that the function only lends, in another one.
pub fn season_limits() -> (&'static (u32, bool), &'static str) {
    (&(12, true), "months")
}

/// Fails with an error, or gives the values of both pairs.
pub fn measured(one: &str, other: &str) -> Result<((u32, u32), (u32, u32)), ParseIntError> {
    let (one, other): (u32, u32) = (one.parse()?, other.parse()?);
    Ok((
        (one, other),
        (one.wrapping_add(other), one.wrapping_mul(other)),
    ))
}

/// A `None` is one `nil` in place of two results, which a native module cannot say.
pub fn trailing(days: u32) -> (u32, Option<(u32, u32)>) {
    (days, days.checked_sub(1).map(|before| (before, days)))
}

/// Pairs in a pair, later.
pub async fn sorted_fruit_later(fruit: &str) -> ((&str, String), (bool, Vec<String>)) {
    sorted_fruit(fruit)
}

pub fn halves(text: &str) -> (&str, &str) {
    text.split_at(text.floor_char_boundary(text.len() / 2))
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

/// Borrows its arguments, and gives a result of its own.
pub async fn soaked(fruit: &str, juice: &[u8]) -> Vec<u8> {
    [fruit.as_bytes(), juice].concat()
}

/// A part of the argument, so Rust borrows it.
pub async fn pitted(fruit: &str) -> &str {
    fruit.strip_suffix(" stone").unwrap_or(fruit)
}

/// Can be missing.
pub async fn blossom(tree: &str) -> Option<String> {
    (!tree.is_empty()).then(|| format!("{tree} blossom"))
}

/// Fails with an error that says its kind.
pub async fn count_later(text: &str) -> Result<u32, ParseIntError> {
    text.parse()
}

/// Fails with an error without a kind.
pub async fn weigh_later(grams: f64) -> Result<f64, Rotten> {
    weigh(grams)
}

/// Gives nothing.
pub async fn compost(_fruit: &str) {}

pub async fn spoil(fruit: &str) -> u32 {
    panic!("spoiled {fruit}")
}

/// Two results, parts of the argument.
pub async fn halves_later(text: &str) -> (&str, &str) {
    halves(text)
}

/// Two results that can both be missing.
pub async fn key_and_value_later(line: &str) -> Option<(&str, &str)> {
    key_and_value(line)
}

pub async fn doubled_u64_later(number: Option<u64>) -> Option<u64> {
    doubled_u64(number)
}

pub async fn doubled_i64_later(number: Option<i64>) -> Option<i64> {
    doubled_i64(number)
}

/// Takes an object, which stays on the thread of the script.
pub async fn sniff(basket: &Basket) -> usize {
    basket.count()
}

/// Gives an object.
pub async fn gather(fruit: &str) -> Basket {
    let mut basket = Basket::new();
    basket.put(fruit);
    basket
}

thread_local! {
    /// How many branches this thread has pruned.
    static PRUNED: Cell<u32> = const { Cell::new(0) };
}

pub fn prune(branches: u32) {
    PRUNED.set(PRUNED.get().saturating_add(branches));
}

/// Keeps the future of an `async fn` on its thread, if it holds one across an `await`.
struct OnItsThread(PhantomData<*const ()>);

/// So that rustc keeps it to the end of the function.
impl Drop for OnItsThread {
    fn drop(&mut self) {}
}

/// What [`prune`] has counted on the thread of the script, so its future has to stay there.
pub async fn pruned() -> u32 {
    let _on_its_thread = OnItsThread(PhantomData);
    // Without an `await`, the future would hold nothing.
    std::future::ready(()).await;
    PRUNED.get()
}

/// Functions that wait, and count what becomes of their futures. A test compares what was with what is. Only a `tokio`
/// runtime can run those that wait.
pub mod ripening {
    use std::{
        sync::atomic::{AtomicU32, Ordering},
        thread,
        time::Duration,
    };

    use tokio::{runtime::Handle, time};

    static STARTED: AtomicU32 = AtomicU32::new(0);
    static FINISHED: AtomicU32 = AtomicU32::new(0);
    static DROPPED: AtomicU32 = AtomicU32::new(0);
    static BELLS: AtomicU32 = AtomicU32::new(0);

    /// How often the functions that wait for the bell look for it.
    const LOOK: Duration = Duration::from_millis(1);

    /// What a future holds while it runs.
    struct Guard;

    impl Guard {
        fn new() -> Self {
            STARTED.fetch_add(1, Ordering::SeqCst);
            Self
        }

        fn finish(self, result: &str) -> String {
            FINISHED.fetch_add(1, Ordering::SeqCst);
            result.to_owned()
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, Ordering::SeqCst);
        }
    }

    pub async fn wait(milliseconds: u32) -> String {
        let guard = Guard::new();
        time::sleep(Duration::from_millis(milliseconds.into())).await;
        guard.finish("ripe")
    }

    /// Waits until the bell has rung this often.
    pub async fn until_bell(rings: u32) -> String {
        let guard = Guard::new();
        while bells() < rings {
            time::sleep(LOOK).await;
        }
        guard.finish("rung")
    }

    /// As [`until_bell`], but blocks its thread, so nothing can stop it.
    pub async fn deaf_until_bell(rings: u32) -> String {
        let guard = Guard::new();
        while bells() < rings {
            thread::sleep(LOOK);
        }
        guard.finish("rung")
    }

    /// As [`until_bell`], with four results.
    pub async fn counted_until_bell(rings: u32) -> ((String, u32), (bool, u32)) {
        let guard = Guard::new();
        while bells() < rings {
            time::sleep(LOOK).await;
        }
        ((guard.finish("rung"), rings), (true, bells()))
    }

    pub fn ring() {
        BELLS.fetch_add(1, Ordering::SeqCst);
    }

    pub fn bells() -> u32 {
        BELLS.load(Ordering::SeqCst)
    }

    pub fn started() -> u32 {
        STARTED.load(Ordering::SeqCst)
    }

    pub fn finished() -> u32 {
        FINISHED.load(Ordering::SeqCst)
    }

    pub fn dropped() -> u32 {
        DROPPED.load(Ordering::SeqCst)
    }

    /// Which runtime runs it.
    pub async fn runtime() -> String {
        Handle::current().id().to_string()
    }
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

pub fn glued(parts: Vec<&[u8]>) -> Vec<u8> {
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

pub fn inked(text: &str) -> Option<Vec<u8>> {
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
