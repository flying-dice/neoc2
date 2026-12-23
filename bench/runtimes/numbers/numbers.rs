fn work() -> String {
    let (mut x, mut sum) = (std::hint::black_box(0.5_f64), 0.0);
    for _ in 0..5_000_000 {
        x = 3.75 * x * (1.0 - x);
        sum += x / (1.0 + x);
    }
    format!("{sum:.9} {x:.9}")
}
