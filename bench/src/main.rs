//! `bench SIDE CASE N` prints the nanoseconds per operation of neoc (`rust`) or its twin (`cpp`).

use luau_vm::{CountingAllocator, Object, Vm};
use std::{env, time::Instant};

/// As in `neoc`.
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// `twin.cpp`. Its errors end the process there, so nothing unwinds out of it.
unsafe extern "C" {
    fn twin_script(source: *const u8, size: usize);
    fn twin_start(times: u64);
}

/// Can panic, so that catching a panic is part of what a call costs.
fn add_positive(a: f64, b: f64) -> f64 {
    assert!(a >= 0.0, "negative");
    a + b
}

fn next(count: u64) -> u64 {
    count + 1
}

struct Counter(f64);

fn count(counter: &mut Counter, by: f64) -> f64 {
    counter.0 += by;
    counter.0
}

fn script(source: &str) -> Result<(), luau_vm::Error> {
    let mut vm = Vm::new()?;
    vm.register(c"one", |state| state.return_number(1.0))?;
    vm.register(c"add", |state| {
        let sum = state.number(1) + state.number(2);
        state.return_number(sum)
    })?;
    vm.register(c"size", |state| {
        let size = state.text(1).len();
        state.return_number(size as f64)
    })?;
    vm.offer(c"typed", add_positive)?;
    vm.offer(c"next_u64", next)?;
    vm.offer(c"counter", || Object::new(Counter(0.0)))?;
    vm.offer(c"count", count)?;
    vm.run(c"=bench", source.as_bytes())
}

fn main() -> Result<(), luau_vm::Error> {
    let args: Vec<String> = env::args().collect();
    let [_, side, case, n] = &args[..] else {
        panic!("usage: bench rust|cpp one|add|typed|u64|object|size|loop|start N");
    };
    let n: u64 = n.parse().expect("N is a number");
    assert!(side == "rust" || side == "cpp", "no side {side}");
    let (step, sum) = match case.as_str() {
        "one" => ("sum += one()", n),
        "add" => ("sum += add(i, 1)", n * (n + 1) / 2 + n),
        "typed" => ("sum += typed(i, 1)", n * (n + 1) / 2 + n),
        "u64" => ("sum = next_u64(sum)", n),
        "object" => ("sum = count(counter, 1)", n),
        "size" => ("sum += size(\"hello world\")", 11 * n),
        "loop" => ("sum += 1", n),
        "start" => ("", 0),
        _ => panic!("no case {case}"),
    };
    // One text for both sides. It checks its own result.
    let source = format!(
        "local sum, counter = 0, counter()\nfor i = 1, {n} do {step} end\nassert(tostring(sum) == '{sum}')"
    );

    let start = Instant::now();
    match (side.as_str(), case.as_str()) {
        ("rust", "start") => (0..n).try_for_each(|_| Vm::new().map(drop))?,
        ("rust", _) => script(&source)?,
        // SAFETY: needs nothing.
        (_, "start") => unsafe { twin_start(n) },
        // SAFETY: the pointer and size are of one text, which outlives the call.
        _ => unsafe { twin_script(source.as_ptr(), source.len()) },
    }
    let ns = start.elapsed().as_nanos() as f64 / n as f64;
    println!("{side} {case} ns/op {ns:.4}");
    Ok(())
}
