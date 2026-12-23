
fn main() {
    let mut times = Vec::new();
    let mut result = None;
    for _ in 0..std::hint::black_box(@REPEATS@) {
        let begin = std::time::Instant::now();
        let value = std::hint::black_box(work());
        times.push(begin.elapsed().as_nanos());
        assert!(result.replace(value.clone()).is_none_or(|last| last == value), "result changed");
    }
    println!("{}", result.unwrap());
    let later = &mut times.split_off(times.len() / 2);
    later.sort();
    eprintln!("ns {}", (later[(later.len() - 1) / 2] + later[later.len() / 2]) / 2);
}
