//! A clock, and what `@lute/time` calculates with durations. A duration is a pair: whole seconds, and the nanoseconds on top of
//! them.
//!
//! Each function takes the steps of `lute/time/src/time.cpp` in Lute 1.0.0, in the same order, because each one rounds. So scripts
//! get the same digits. C++ does not say what happens to a number that has no room in an `int64_t`. Here the seconds are no
//! number then.

use std::{sync::LazyLock, time::Instant};

const NANOSECONDS_PER_SECOND: i64 = 1_000_000_000;
const NANOSECONDS_PER_MILLISECOND: f64 = 1e6;
const NANOSECONDS_PER_MICROSECOND: f64 = 1e3;
const MICROSECONDS_PER_SECOND: f64 = 1e6;
const NO_DURATION: (f64, f64) = (f64::NAN, 0.0);

/// Nanoseconds since the first call, on a clock that never goes back. Exact for 104 days, and then to
/// two nanoseconds, and to twice as many each time that the time doubles.
pub fn now() -> f64 {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);
    let first_call = *FIRST_CALL;
    first_call.elapsed().as_nanos() as f64
}

/// The duration of so many seconds. A part of a nanosecond is left out, as in all of these.
pub fn from_seconds(seconds: f64) -> (f64, f64) {
    let nanoseconds = (seconds.fract() * NANOSECONDS_PER_SECOND as f64).trunc();
    whole(seconds).map_or(NO_DURATION, |seconds| (seconds as f64, nanoseconds))
}

pub fn from_milliseconds(milliseconds: f64) -> (f64, f64) {
    from_nanoseconds(milliseconds * NANOSECONDS_PER_MILLISECOND)
}

pub fn from_microseconds(microseconds: f64) -> (f64, f64) {
    let rest = microseconds % MICROSECONDS_PER_SECOND;
    let nanoseconds = (rest * NANOSECONDS_PER_MICROSECOND).trunc();
    let seconds = whole(microseconds / MICROSECONDS_PER_SECOND);
    seconds.map_or(NO_DURATION, |seconds| (seconds as f64, nanoseconds))
}

/// 0 for less than that.
pub fn from_nanoseconds(nanoseconds: f64) -> (f64, f64) {
    if nanoseconds < 0.0 {
        return (0.0, 0.0);
    }
    whole(nanoseconds).map_or(NO_DURATION, |nanoseconds| {
        let seconds = nanoseconds / NANOSECONDS_PER_SECOND;
        (
            seconds as f64,
            (nanoseconds % NANOSECONDS_PER_SECOND) as f64,
        )
    })
}

/// A duration times `factor`. 0 if that is less.
pub fn multiply(seconds: f64, nanoseconds: f64, factor: f64) -> (f64, f64) {
    from_nanoseconds(in_nanoseconds(seconds, nanoseconds) * factor)
}

/// As [`multiply`], for a duration that is divided.
pub fn divide(seconds: f64, nanoseconds: f64, divisor: f64) -> (f64, f64) {
    from_nanoseconds(in_nanoseconds(seconds, nanoseconds) / divisor)
}

/// Rounded once, and not after each of the two steps.
fn in_nanoseconds(seconds: f64, nanoseconds: f64) -> f64 {
    let seconds = seconds as i128 * i128::from(NANOSECONDS_PER_SECOND);
    (seconds + nanoseconds as i128) as f64
}

/// Without its fraction, or nothing if an `i64` has no room for it.
fn whole(number: f64) -> Option<i64> {
    const LIMIT: f64 = (1_u64 << 63) as f64;

    (-LIMIT..LIMIT).contains(&number).then_some(number as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All from Lute 1.0.0.
    #[test]
    fn a_duration_has_the_digits_that_it_has_in_lute() {
        let results = [
            (from_seconds(1.2), (1.0, 199_999_999.0)),
            (from_seconds(2_f64.powi(40)), (2_f64.powi(40), 0.0)),
            (from_microseconds(999_999.5), (0.0, 999_999_500.0)),
            (from_microseconds(1_000_000.3), (1.0, 300.0)),
            (from_milliseconds(1000.3), (1.0, 300_000.0)),
            // More nanoseconds than an `f64` holds exactly.
            (from_milliseconds(1e10 + 0.3), (1e7, 300_000.0)),
            (from_nanoseconds(1_500_000_000.9), (1.0, 500_000_000.0)),
            (multiply(1.0, 500_000_000.0, 0.7), (1.0, 49_999_999.0)),
            (
                multiply(31_535_999.0, 999_999_999.0, 1.0),
                (31_536_000.0, 0.0),
            ),
            (multiply(1.0, 500_000_000.0, -1e300), (0.0, 0.0)),
            (divide(1.0, 500_000_000.0, 0.7), (2.0, 142_857_142.0)),
            (
                divide(2_147_483_647.0, 999_999_999.0, 3.0),
                (715_827_882.0, 666_666_624.0),
            ),
            (divide(0.0, 1.0, 1e-9), (0.0, 999_999_999.0)),
        ];
        for (result, expected) in results {
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn what_has_no_room_is_no_duration() {
        for (seconds, _) in [
            from_seconds(2_f64.powi(63)),
            from_microseconds(1e300),
            from_milliseconds(1e13),
            multiply(1.0, 0.0, f64::INFINITY),
            multiply(1.0, 0.0, f64::NAN),
            divide(1.0, 0.0, 0.0),
            divide(0.0, 0.0, 0.0),
        ] {
            assert!(seconds.is_nan());
        }
    }
}
