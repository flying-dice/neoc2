static ITEMS: std::sync::LazyLock<Vec<u64>> = std::sync::LazyLock::new(|| {
    let mut seed = 1;
    let next = |_| {
        seed = (seed * 16807) % 2147483647;
        seed
    };
    (0..100_000).map(next).collect()
});

fn work() -> String {
    let mut sorted = std::hint::black_box(&*ITEMS).clone();
    sorted.sort_by(|a, b| b.cmp(a));
    let sum: u64 = sorted.iter().enumerate().map(|(i, item)| item * (i as u64 % 10)).sum();
    format!("{} {} {sum}", sorted[0], sorted[sorted.len() - 1])
}
