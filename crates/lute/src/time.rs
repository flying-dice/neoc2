use std::{sync::LazyLock, time::Instant};

/// Nanoseconds since the first call, on a clock that never goes back. Every one is exact for 104 days, and then every
/// second one.
pub fn now() -> f64 {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);
    let first_call = *FIRST_CALL;
    first_call.elapsed().as_nanos() as f64
}
