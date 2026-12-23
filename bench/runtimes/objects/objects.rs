struct Point {
    x: u64,
    y: u64,
}

impl Point {
    fn norm(&self) -> u64 {
        self.x * self.x + self.y * self.y
    }
}

fn work() -> String {
    let mut keep: Vec<Option<Box<Point>>> = (0..10_000).map(|_| None).collect();
    let mut total = 0;
    for i in 0..std::hint::black_box(300_000_u64) {
        let point = std::hint::black_box(Box::new(Point { x: i % 100, y: i % 7 }));
        total += point.norm();
        keep[(i % 10_000) as usize] = Some(point);
    }
    format!("{total} {}", keep[9999].as_ref().unwrap().norm())
}
