//! A clock, and what `@lute/time` calculates with durations. A duration is a pair: whole seconds, and the nanoseconds on top of
//! them. Both are
//! below 0, or neither, and a part of a nanosecond is left out. What has no room in a duration gives NaN for the seconds.
//!
//! Each function takes the steps of `lute/time/src/time.cpp` in Lute 1.0.0, in the same order, because each one rounds. So scripts
//! get the same digits. C++ does not say what happens to a number that has no room in an `int64_t`, which is what gives NaN here.

use std::{sync::LazyLock, time::Instant};

const NANOSECONDS_PER_SECOND: i64 = 1_000_000_000;
const NANOSECONDS_PER_MILLISECOND: f64 = 1e6;
const NANOSECONDS_PER_MICROSECOND: f64 = 1e3;
const MICROSECONDS_PER_SECOND: f64 = 1e6;
const NO_DURATION: (f64, f64) = (f64::NAN, 0.0);

/// The time since the first call, on a clock that never goes back.
pub fn now() -> (f64, f64) {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);
    let first_call = *FIRST_CALL;
    let time = first_call.elapsed();
    (time.as_secs() as f64, time.subsec_nanos().into())
}

/// The seconds from an earlier time to another one, or below 0 if it is the later one. Each time has whole seconds, and nanoseconds on
/// top of them. As in Lute, only the first 7 digits or so are right, which is what an `f32` holds.
pub fn seconds_between(
    earlier_seconds: f64,
    earlier_nanoseconds: f64,
    seconds: f64,
    nanoseconds: f64,
) -> f64 {
    let mut whole_seconds = seconds - earlier_seconds;
    let mut rest = nanoseconds - earlier_nanoseconds;
    if rest < 0.0 {
        whole_seconds -= 1.0;
        rest += NANOSECONDS_PER_SECOND as f64;
    }
    (whole_seconds + rest / NANOSECONDS_PER_SECOND as f64) as f32 as f64
}

/// The duration of so many seconds, which can be below 0.
pub fn from_seconds(seconds: f64) -> (f64, f64) {
    pair(seconds, seconds.fract() * NANOSECONDS_PER_SECOND as f64)
}

/// The duration of so many milliseconds, or 0 if they are below 0.
pub fn from_milliseconds(milliseconds: f64) -> (f64, f64) {
    from_nanoseconds(milliseconds * NANOSECONDS_PER_MILLISECOND)
}

/// The duration of so many microseconds. As in Lute, exactly 1,000,000 of them are no whole second, but 1,000,000,000 nanoseconds.
pub fn from_microseconds(microseconds: f64) -> (f64, f64) {
    let (seconds, rest) = if microseconds > MICROSECONDS_PER_SECOND {
        (
            microseconds / MICROSECONDS_PER_SECOND,
            microseconds % MICROSECONDS_PER_SECOND,
        )
    } else {
        (0.0, microseconds)
    };
    pair(seconds, rest * NANOSECONDS_PER_MICROSECOND)
}

/// The duration of so many nanoseconds, or 0 if they are below 0.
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

/// A duration times `factor`, or 0 if that is below 0.
pub fn multiply(seconds: f64, nanoseconds: f64, factor: f64) -> (f64, f64) {
    from_nanoseconds(in_nanoseconds(seconds, nanoseconds) * factor)
}

/// As [`multiply`], for a duration that is divided.
pub fn divide(seconds: f64, nanoseconds: f64, divisor: f64) -> (f64, f64) {
    from_nanoseconds(in_nanoseconds(seconds, nanoseconds) / divisor)
}

/// Rounded once, and not after each of the two steps. NaN if either has no room in an `i64`.
fn in_nanoseconds(seconds: f64, nanoseconds: f64) -> f64 {
    let (Some(seconds), Some(nanoseconds)) = (whole(seconds), whole(nanoseconds)) else {
        return f64::NAN;
    };
    let sum = i128::from(seconds) * i128::from(NANOSECONDS_PER_SECOND) + i128::from(nanoseconds);
    if sum < 0 {
        // Lute has it in a `uint64_t`, so a duration below 0 is a very long one here.
        return sum as u64 as f64;
    }
    sum as f64
}

/// The duration of these two, without their fractions.
fn pair(seconds: f64, nanoseconds: f64) -> (f64, f64) {
    match (whole(seconds), whole(nanoseconds)) {
        (Some(seconds), Some(nanoseconds)) => (seconds as f64, nanoseconds as f64),
        _ => NO_DURATION,
    }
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
            (from_seconds(-1.5), (-1.0, -500_000_000.0)),
            (from_microseconds(999_999.5), (0.0, 999_999_500.0)),
            (from_microseconds(1_000_000.0), (0.0, 1_000_000_000.0)),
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
            (multiply(-1.0, 0.0, 0.1), (1_844_674_407.0, 270_955_264.0)),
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

    /// From the same steps in C++.
    #[test]
    fn the_time_between_two_others_has_the_digits_of_lute() {
        let (early, late) = ((0.0, 123_456_789.0), (100.0, 5.0));
        let ahead = seconds_between(early.0, early.1, late.0, late.1);
        assert_eq!(ahead, 99.876_541_137_695_31);
        assert_eq!(seconds_between(late.0, late.1, early.0, early.1), -ahead);
        assert_eq!(from_seconds(-ahead), (-99.0, -876_541_137.0));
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
            multiply(2_f64.powi(120), 0.0, 1.0),
            divide(0.0, f64::INFINITY, 1.0),
        ] {
            assert!(seconds.is_nan());
        }
    }
}
