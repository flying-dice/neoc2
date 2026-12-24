//! Prints the nanoseconds that a call from a script to Rust takes, without the loop around it. For the trial of LuaJIT.

use std::time::Instant;

use luau_vm::{Error, Vm};

const CALLS: u32 = 2_000_000;

/// The fastest of 15 runs of a loop with this step.
fn time(step: &str) -> Result<f64, Error> {
    let mut vm = Vm::new()?;
    vm.register(c"one", |state| state.return_number(1.0))?;
    vm.offer(c"add", |a: f64, b: f64| {
        assert!(a >= 0.0, "negative");
        a + b
    })?;
    vm.offer(c"next_u64", |count: u64| count + 1)?;
    vm.offer(c"size", |text: &str| text.len())?;
    vm.offer(c"twice", |text: &str| text.repeat(2))?;
    let source = format!(
        "local sum, big, text = 0, next_u64(0), 'hello world'\nfor i = 1, {CALLS} do {step} end"
    );
    let mut fastest = f64::INFINITY;
    for _ in 0..15 {
        let start = Instant::now();
        vm.run(c"=calls", source.as_bytes())?;
        fastest = fastest.min(start.elapsed().as_nanos() as f64 / f64::from(CALLS));
    }
    Ok(fastest)
}

fn main() -> Result<(), Error> {
    let empty = time("sum = sum + i")?;
    println!("the loop itself: {empty:.1}");
    for (name, step) in [
        ("low-level, no arguments", "sum = sum + one()"),
        ("two numbers", "sum = add(sum, i)"),
        ("text to number", "sum = sum + size(text)"),
        ("text to text", "text = twice('hello world')"),
        ("u64 to u64", "big = next_u64(big)"),
        ("u64 + 1, in the script", "big = big + 1"),
    ] {
        println!("{name}: {:.1}", time(step)? - empty);
    }
    Ok(())
}
