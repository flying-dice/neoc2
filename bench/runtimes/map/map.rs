use std::collections::HashMap;

static WORDS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    let mut seed = 1;
    let next = |_| {
        seed = (seed * 171 + 11213) % 53125;
        format!("w{}", seed % 5000)
    };
    (0..500_000).map(next).collect()
});

fn work() -> String {
    let mut counts: HashMap<&str, u32> = HashMap::new();
    for word in std::hint::black_box(&*WORDS) {
        *counts.entry(word).or_insert(0) += 1;
    }
    let most = counts.values().max().unwrap();
    let seven = counts.get("w7").copied().unwrap_or(0);
    format!("{} {most} {seven}", counts.len())
}
