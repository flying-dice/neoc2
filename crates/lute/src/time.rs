use std::{sync::LazyLock, time::Instant};

/// Nanoseconds since the first call, on a clock that never goes back. Exact for 104 days, and then to
/// two nanoseconds, and to twice as many each time that the time doubles.
pub fn now() -> f64 {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);
    let first_call = *FIRST_CALL;
    first_call.elapsed().as_nanos() as f64
}

const NANOSECONDS_PER_SECOND: u128 = 1_000_000_000;

/// A duration times `factor`, as whole seconds and the nanoseconds on top of them. If the factor is a whole number, not
/// a nanosecond is lost. Otherwise the nanoseconds can be a second or more. Below 0 if the factor is, and infinite or no
/// number if the result is.
pub fn multiply(seconds: f64, nanoseconds: f64, factor: f64) -> (f64, f64) {
    let exact = || {
        let nanoseconds = in_nanoseconds(seconds, nanoseconds)?;
        nanoseconds.checked_mul(whole(factor)?).map(split)
    };
    exact().unwrap_or_else(|| {
        let seconds = seconds * factor;
        carry(seconds, nanoseconds * factor)
    })
}

/// As [`multiply`], for a duration that is divided. A part of a nanosecond is left out.
pub fn divide(seconds: f64, nanoseconds: f64, divisor: f64) -> (f64, f64) {
    let exact = || {
        let nanoseconds = in_nanoseconds(seconds, nanoseconds)?;
        nanoseconds.checked_div(whole(divisor)?).map(split)
    };
    exact().unwrap_or_else(|| carry(seconds / divisor, nanoseconds / divisor))
}

fn in_nanoseconds(seconds: f64, nanoseconds: f64) -> Option<u128> {
    Some(whole(seconds)? * NANOSECONDS_PER_SECOND + whole(nanoseconds)?)
}

/// Nothing from 2^53 on, where a number no longer stands for one whole number only.
fn whole(number: f64) -> Option<u128> {
    let is_whole = (0.0..9_007_199_254_740_992.0).contains(&number) && number.fract() == 0.0;
    is_whole.then_some(number as u128)
}

fn split(nanoseconds: u128) -> (f64, f64) {
    let (seconds, rest) = (
        nanoseconds / NANOSECONDS_PER_SECOND,
        nanoseconds % NANOSECONDS_PER_SECOND,
    );
    (seconds as f64, rest as f64)
}

/// The part of a second in the seconds becomes nanoseconds.
fn carry(seconds: f64, nanoseconds: f64) -> (f64, f64) {
    let part = (seconds - seconds.floor()) * NANOSECONDS_PER_SECOND as f64;
    let nanoseconds = (part + nanoseconds).floor();
    (seconds.floor(), nanoseconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_factor_or_divisor_loses_nothing() {
        let results = [
            (
                multiply(0.0, 999_999_999.0, 1_000_000_001.0),
                (999_999_999.0, 999_999_999.0),
            ),
            (divide(4.0, 2.0, 3.0), (1.0, 333_333_334.0)),
            (multiply(1.0, 500_000_000.0, 0.0), (0.0, 0.0)),
            (multiply(1.0, 500_000_000.0, 0.5), (0.0, 750_000_000.0)),
        ];
        for (result, expected) in results {
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn what_is_no_duration_is_below_0_or_not_finite() {
        assert!(multiply(1.0, 0.0, -1.0).0 < 0.0);
        assert!(!divide(1.0, 0.0, 0.0).0.is_finite());
        assert!(multiply(0.0, 0.0, f64::INFINITY).0.is_nan());
        assert!(multiply(9e15, 0.0, 9e15).0 > 9e15);
    }
}
