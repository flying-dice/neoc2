//! The native module that the tests load.

use std::{
    fmt,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

use neoc_module::{Data, ErrorCode, Module};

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

/// The names and sizes.
const PEARS: [(&str, f64); 2] = [("Conference", 3.0), ("Williams", 5.0)];

fn first_word(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or_default()
}

fn sell(count: u32) -> Result<u32, SoldOut> {
    3_u32.checked_sub(count).ok_or(SoldOut)
}

/// The name and the size of each pear that is large enough.
fn list(options: Data) -> Data {
    let smallest = options.get("smallest").as_number().unwrap_or(0.0);
    let pears = PEARS.into_iter().filter(|(_, size)| *size >= smallest);
    let row = |(name, size): (&str, f64)| {
        Data::Map(
            [
                ("name".to_owned(), name.into()),
                ("size".to_owned(), size.into()),
            ]
            .into(),
        )
    };
    Data::List(pears.map(row).collect())
}

/// Without a second word there is none.
fn second_word(text: &str) -> Option<&str> {
    text.split_whitespace().nth(1)
}

fn size_of(name: &str) -> Option<f64> {
    let mut pears = PEARS.into_iter();
    pears.find_map(|(known, size)| (known == name).then_some(size))
}

/// How often anyone has called this, from whichever VM.
fn visit() -> u32 {
    static VISITS: AtomicU32 = AtomicU32::new(0);
    VISITS.fetch_add(1, Ordering::Relaxed) + 1
}

/// Returns once it was called twice, so the first call waits for the second. The shop closes after 10 seconds.
fn meet(name: &str) -> Option<&str> {
    static HERE: Mutex<u32> = Mutex::new(0);
    static SECOND_CAME: Condvar = Condvar::new();
    let mut here = HERE.lock().unwrap();
    *here += 1;
    SECOND_CAME.notify_all();
    let wait = SECOND_CAME.wait_timeout_while(here, Duration::from_secs(10), |here| *here < 2);
    let is_over = wait.unwrap().1.timed_out();
    (!is_over).then_some(name)
}

/// The first word, and what follows it.
fn split(text: &str) -> (&str, &str) {
    let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
    (first, rest)
}

/// The size and the place in the list, or nothing for a pear that is not there.
fn find(name: &str) -> Option<(f64, u32)> {
    let mut pears = PEARS.into_iter().zip(1..);
    pears.find_map(|((known, size), place)| (known == name).then_some((size, place)))
}

/// Of so many pears, in grams. Nothing without a count, or for more than a `u64` holds.
fn weigh(count: Option<u64>) -> Option<u64> {
    count?.checked_mul(150)
}

fn ripen(milliseconds: u32) {
    thread::sleep(Duration::from_millis(milliseconds.into()));
}

fn broken() {
    panic!("a bug");
}

neoc_module::export!(|| {
    let numbers = Module::new()
        .function("largest", || u64::MAX)
        .function("position", |position: usize| position);
    Module::new()
        .function("count", || 3)
        .function("copies", |text: &str, count: u8| text.repeat(count.into()))
        .function("first_word", first_word)
        .function("second_word", second_word)
        .function("sell", sell)
        .function("list", list)
        .function("size_of", size_of)
        .function("split", split)
        .function("find", find)
        .function("weigh", weigh)
        .function("visit", visit)
        .function("broken", broken)
        .function_on_thread("meet", meet)
        .function_on_thread("ripen", ripen)
        .function_on_thread("sell_later", sell)
        .function_on_thread("broken_later", broken)
        .module("numbers", numbers)
});
