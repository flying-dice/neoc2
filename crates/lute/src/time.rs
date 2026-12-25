use std::{sync::LazyLock, time::Instant};

/// Nanoseconds since the first call, on a clock that never goes back. Exact for 104 days, and then to
/// two nanoseconds, and to twice as many each time that the time doubles.
pub fn now() -> f64 {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);
    let first_call = *FIRST_CALL;
    first_call.elapsed().as_nanos() as f64
}

const NANOSECONDS_PER_SECOND: u128 = 1_000_000_000;

/// A duration times `factor`, as whole seconds and the nanoseconds on top of them. A part of a nanosecond is left out if
/// the factor is a whole number, and rounded if not, because 0.7 is stored as a little less than that. Below 0 if the
/// factor is and the duration is not 0, and infinite or no number if the result is.
pub fn multiply(seconds: f64, nanoseconds: f64, factor: f64) -> (f64, f64) {
    let exact = || {
        let nanoseconds = in_nanoseconds(seconds, nanoseconds)?;
        let (numerator, denominator) = fraction(factor)?;
        rounded(nanoseconds.checked_mul(numerator)?, denominator)
    };
    exact().unwrap_or_else(|| {
        let is_rounded = factor.fract() != 0.0;
        carry(seconds * factor, nanoseconds * factor, is_rounded)
    })
}

/// As [`multiply`], for a duration that is divided.
pub fn divide(seconds: f64, nanoseconds: f64, divisor: f64) -> (f64, f64) {
    let exact = || {
        let nanoseconds = in_nanoseconds(seconds, nanoseconds)?;
        let (numerator, denominator) = fraction(divisor)?;
        if denominator == 1 {
            return nanoseconds.checked_div(numerator).map(split);
        }
        rounded(nanoseconds.checked_mul(denominator)?, numerator)
    };
    exact().unwrap_or_else(|| {
        let is_rounded = divisor.fract() != 0.0;
        carry(seconds / divisor, nanoseconds / divisor, is_rounded)
    })
}

fn in_nanoseconds(seconds: f64, nanoseconds: f64) -> Option<u128> {
    Some(whole(seconds)? * NANOSECONDS_PER_SECOND + whole(nanoseconds)?)
}

/// Nothing if it is below 0, or so large that a `u128` has no room for as many seconds in nanoseconds.
fn whole(number: f64) -> Option<u128> {
    const TOO_LARGE: f64 = (1_u128 << 97) as f64;

    let is_whole = (0.0..TOO_LARGE).contains(&number) && number.fract() == 0.0;
    is_whole.then_some(number as u128)
}

/// The two whole numbers that this one is exactly, as a numerator and a denominator. Nothing if it is below 0 or needs
/// large ones.
fn fraction(number: f64) -> Option<(u128, u128)> {
    /// Until then, the denominator fits into a `u128`.
    const MAX_HALVINGS: i32 = 126;

    // A number is stored as a whole one, and how often to halve it.
    let doubled = |times| number * 2_f64.powi(times);
    let halvings = (0..=MAX_HALVINGS).find(|&times| doubled(times).fract() == 0.0)?;
    Some((whole(doubled(halvings))?, 1 << halvings))
}

fn rounded(numerator: u128, denominator: u128) -> Option<(f64, f64)> {
    let nanoseconds = numerator
        .checked_add(denominator / 2)?
        .checked_div(denominator)?;
    Some(split(nanoseconds))
}

fn split(nanoseconds: u128) -> (f64, f64) {
    let (seconds, rest) = (
        nanoseconds / NANOSECONDS_PER_SECOND,
        nanoseconds % NANOSECONDS_PER_SECOND,
    );
    (seconds as f64, rest as f64)
}

/// The part of a second in the seconds becomes nanoseconds, and a billion of those a second.
fn carry(seconds: f64, nanoseconds: f64, is_rounded: bool) -> (f64, f64) {
    // Below 0 it only matters whether it is infinite. What is just below would become 0.
    if seconds < 0.0 || nanoseconds < 0.0 {
        return (seconds.min(nanoseconds).min(-1.0), 0.0);
    }
    let per_second = NANOSECONDS_PER_SECOND as f64;
    let nanoseconds = seconds.fract() * per_second + nanoseconds;
    let nanoseconds = if is_rounded {
        nanoseconds.round()
    } else {
        nanoseconds.floor()
    };
    (
        seconds.floor() + (nanoseconds / per_second).floor(),
        nanoseconds % per_second,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_factor_or_divisor_loses_a_nanosecond() {
        let results = [
            (
                multiply(0.0, 999_999_999.0, 1_000_000_001.0),
                (999_999_999.0, 999_999_999.0),
            ),
            (multiply(0.0, 3.0, 1e16 + 2.0), (30_000_000.0, 6.0)),
            (
                divide(2_f64.powi(62) + 25600.0, 0.0, 1000.0),
                (4_611_686_018_427_413.0, 504_000_000.0),
            ),
            (divide(4.0, 2.0, 3.0), (1.0, 333_333_334.0)),
            (multiply(1.0, 500_000_000.0, 0.0), (0.0, 0.0)),
            (multiply(1.0, 500_000_000.0, 0.5), (0.0, 750_000_000.0)),
            (multiply(0.0, 800_000_000.0, 1.5), (1.0, 200_000_000.0)),
            (multiply(1.0, 0.0, 0.7), (0.0, 700_000_000.0)),
            (divide(3.0, 0.0, 2.5), (1.0, 200_000_000.0)),
            (divide(1.0, 0.0, 0.1), (10.0, 0.0)),
            // Too large to be exact.
            (multiply(9e15, 0.0, 0.1), (9e14, 0.0)),
            (divide(1.0, 0.0, 1e300), (0.0, 0.0)),
            (multiply(1.0, 0.0, 1e-300), (0.0, 0.0)),
            (multiply(1e15, 0.0, 6e-25), (0.0, 1.0)),
        ];
        for (result, expected) in results {
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn what_is_no_duration_is_below_0_or_not_finite() {
        assert!(multiply(1.0, 0.0, -1.0).0 < 0.0);
        assert!(multiply(1.0, 0.0, -1e-20).0 < 0.0);
        assert!(divide(0.0, 1.0, -1e300).0 < 0.0);
        assert!(!divide(1.0, 0.0, 0.0).0.is_finite());
        assert!(!divide(1.0, 0.0, -0.0).0.is_finite());
        assert!(!divide(0.0, 1.0, -0.0).0.is_finite());
        assert!(multiply(0.0, 0.0, f64::INFINITY).0.is_nan());
        assert!(multiply(9e15, 0.0, 9e15).0 > 9e15);
    }
}
