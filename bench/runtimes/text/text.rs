fn work() -> String {
    let count = std::hint::black_box(200_000);
    let pieces: Vec<String> = (1..=count).map(|i| format!("item{i}")).collect();
    let text = pieces.join(",");
    let (mut back, mut total) = (0, 0);
    for piece in text.split(',') {
        back += 1;
        total += piece.len();
    }
    format!("{} {back} {total}", text.len())
}
