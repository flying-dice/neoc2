fn fib(n: u64) -> u64 {
    if n < 2 { n } else { fib(n - 1) + fib(n - 2) }
}

fn work() -> String {
    fib(std::hint::black_box(30)).to_string()
}
