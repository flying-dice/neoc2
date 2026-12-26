//! A clock, and what `@lute/time` calculates with durations. An `f64` alone would lose nanoseconds, so a duration is a pair: whole
//! seconds, and the nanoseconds on top of them. Where the seconds of a result are below 0, infinite or no number, there
//! is no such duration.

use std::{sync::LazyLock, time::Instant};

/// Nanoseconds since the first call, on a clock that never goes back. Exact for 104 days, and then to
/// two nanoseconds, and to twice as many each time that the time doubles.
pub fn now() -> f64 {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);
    let first_call = *FIRST_CALL;
    first_call.elapsed().as_nanos() as f64
}

const NANOSECONDS_PER_SECOND: u128 = 1_000_000_000;

/// A duration times `factor`, as whole seconds and the nanoseconds on top of them. A part of a nanosecond is rounded,
/// because 0.7 is stored as a little less than that. Below 0 if the result is, and infinite or no number if that is.
pub fn multiply(seconds: f64, nanoseconds: f64, factor: f64) -> (f64, f64) {
    let exact = || {
        let nanoseconds = in_nanoseconds(seconds, nanoseconds)?;
        let (numerator, halvings) = fraction(factor)?;
        halved(nanoseconds, numerator, halvings)
    };
    let inexact = inexact_seconds(seconds, nanoseconds) * factor;
    let is_result_finite = [seconds, nanoseconds, factor]
        .into_iter()
        .all(f64::is_finite);
    let inexact = clamped_if(is_result_finite, inexact);
    let is_rounded = true;
    exact().map_or_else(|| inexact_parts(inexact, is_rounded), in_parts)
}

/// As [`multiply`], for a duration that is divided. A part of a nanosecond is left out if the divisor is a whole number.
pub fn divide(seconds: f64, nanoseconds: f64, divisor: f64) -> (f64, f64) {
    let exact = || {
        let nanoseconds = in_nanoseconds(seconds, nanoseconds)?;
        let (numerator, halvings) = fraction(divisor)?;
        divided(nanoseconds, numerator, halvings)
    };
    let inexact = inexact_seconds(seconds, nanoseconds) / divisor;
    let is_result_finite = seconds.is_finite() && nanoseconds.is_finite() && divisor != 0.0;
    let inexact = clamped_if(is_result_finite, inexact);
    let is_rounded = divisor.fract() != 0.0;
    exact().map_or_else(|| inexact_parts(inexact, is_rounded), in_parts)
}

/// How many units a duration has, if a second has `units_per_second`, without a part of a unit. No number for what is no
/// duration.
pub fn count(seconds: f64, nanoseconds: f64, units_per_second: u32) -> f64 {
    let in_units = |number| whole(number)?.checked_mul(units_per_second.into());
    let units = in_units(seconds).zip(in_units(nanoseconds));
    let units = units.and_then(|(units, more)| units.checked_add(more / NANOSECONDS_PER_SECOND));
    units.map_or(f64::NAN, |units| units as f64)
}

fn inexact_seconds(seconds: f64, nanoseconds: f64) -> f64 {
    seconds + nanoseconds / NANOSECONDS_PER_SECOND as f64
}

fn in_nanoseconds(seconds: f64, nanoseconds: f64) -> Option<u128> {
    Some(whole(seconds)? * NANOSECONDS_PER_SECOND + whole(nanoseconds)?)
}

/// Nothing if it is below 0, or so large that a `u128` has no room for as many seconds in nanoseconds.
fn whole(number: f64) -> Option<u128> {
    let (numerator, halvings) = fraction(number)?;
    (halvings == 0).then_some(numerator)
}

/// `(numerator, halvings)`, where the number is exactly `numerator / 2^halvings`. For a whole number `halvings` is 0 and
/// `numerator` below 2^97. For any other `halvings` is from 1 to 1074 and `numerator` below 2^53. Nothing if the number is below
/// 0, or 2^97 and more.
fn fraction(number: f64) -> Option<(u128, u32)> {
    const TOO_LARGE: f64 = (1_u128 << 97) as f64;
    const SIGNIFICAND_BITS: u32 = f64::MANTISSA_DIGITS - 1;
    // The exponent is stored with this added, and as if there were a point behind the first bit of the significand.
    const EXPONENT_BIAS: u32 = 1023;

    if !(0.0..TOO_LARGE).contains(&number) {
        return None;
    }
    if number.fract() == 0.0 {
        return Some((number as u128, 0));
    }
    let bits = number.to_bits();
    let biased_exponent = (bits >> SIGNIFICAND_BITS) as u32;
    let stored = bits & ((1 << SIGNIFICAND_BITS) - 1);
    // The first bit is not stored, unless the number is among the very smallest.
    let (biased_exponent, significand) = match biased_exponent {
        0 => (1, stored),
        _ => (biased_exponent, stored | 1 << SIGNIFICAND_BITS),
    };
    // It is no whole number, so there are fewer of those than halvings.
    let zeros = significand.trailing_zeros();
    let halvings = EXPONENT_BIAS + SIGNIFICAND_BITS - biased_exponent - zeros;
    Some((u128::from(significand >> zeros), halvings))
}

/// The product, halved so often and rounded. Nothing if that needs more than 128 bits.
fn halved(nanoseconds: u128, numerator: u128, halvings: u32) -> Option<u128> {
    if halvings == 0 {
        return nanoseconds.checked_mul(numerator);
    }
    // The product can need more than 128 bits, so this keeps the lower 64 apart. The numerator is below 2^53.
    const LOWER_BITS: u128 = u64::MAX as u128;
    let lower_product = (nanoseconds & LOWER_BITS) * numerator;
    let upper = (nanoseconds >> 64) * numerator + (lower_product >> 64);
    let lower = lower_product & LOWER_BITS;
    let half = |halvings: u32| 1_u128.checked_shl(halvings - 1).unwrap_or(0);
    if halvings > 64 {
        // `lower` is less than one unit of `upper`, and half of the divisor is a whole number of those. So it changes nothing.
        let halvings = halvings - 64;
        return Some((upper + half(halvings)).checked_shr(halvings).unwrap_or(0));
    }
    let upper = upper.checked_mul(1 << (64 - halvings))?;
    upper.checked_add((lower + half(halvings)) >> halvings)
}

/// The quotient, doubled as often as the divisor is halved. Rounded if that is at all, and else without its fraction.
/// Nothing if the divisor is 0 or the result needs more than 128 bits.
fn divided(nanoseconds: u128, divisor: u128, halvings: u32) -> Option<u128> {
    let mut quotient = nanoseconds.checked_div(divisor)?;
    let mut remainder = nanoseconds % divisor;
    for _ in 0..halvings {
        remainder *= 2;
        let next_bit_is_one = remainder >= divisor;
        quotient = quotient.checked_mul(2)? + u128::from(next_bit_is_one);
        if next_bit_is_one {
            remainder -= divisor;
        }
    }
    let is_rounded_up = halvings > 0 && remainder * 2 >= divisor;
    quotient.checked_add(is_rounded_up.into())
}

fn in_parts(nanoseconds: u128) -> (f64, f64) {
    let seconds = nanoseconds / NANOSECONDS_PER_SECOND;
    let rest = nanoseconds % NANOSECONDS_PER_SECOND;
    (seconds as f64, rest as f64)
}

/// A finite result can have no room in an `f64`. Then this gives the largest instead.
fn clamped_if(is_result_finite: bool, seconds: f64) -> f64 {
    if is_result_finite {
        seconds.clamp(f64::MIN, f64::MAX)
    } else {
        seconds
    }
}

/// For a number below 0, of 2^97 or more, or none at all, and for a result that is longer than any duration: as exact as an
/// `f64` is.
fn inexact_parts(seconds: f64, is_rounded: bool) -> (f64, f64) {
    if !(seconds.is_finite() && seconds > 0.0) {
        return (seconds.floor(), 0.0);
    }
    let nanoseconds = seconds.fract() * NANOSECONDS_PER_SECOND as f64;
    if !is_rounded {
        return (seconds.floor(), nanoseconds.floor());
    }
    let nanoseconds = nanoseconds.round();
    if nanoseconds == NANOSECONDS_PER_SECOND as f64 {
        return (seconds.floor() + 1.0, 0.0);
    }
    (seconds.floor(), nanoseconds)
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
            // Beyond 128 bits on the way. 0.1 is stored as a little more than that.
            (multiply(9e15, 0.0, 0.1), (9e14, 49_960_036.0)),
            (
                multiply(2_f64.powi(47) + 2_f64.powi(45), 0.0, 0.5 + 2_f64.powi(-53)),
                (87_960_930_222_080.0, 19_531_250.0),
            ),
            (
                divide(9e15, 1.0, 0.7),
                (12_857_142_857_142_857.0, 958_531_203.0),
            ),
            (divide(1.0, 0.0, 1e300), (0.0, 0.0)),
            (multiply(1.0, 0.0, 1e-300), (0.0, 0.0)),
            (multiply(9e15, 0.0, f64::from_bits(1)), (0.0, 0.0)),
            (multiply(9e15, 0.0, 0.75), (6.75e15, 0.0)),
            (multiply(1e15, 0.0, 6e-25), (0.0, 1.0)),
            // More than an exact result starts from.
            (multiply(2_f64.powi(97), 0.0, 2_f64.powi(-98)), (0.0, 5e8)),
            (divide(2_f64.powi(97), 0.0, 2_f64.powi(98)), (0.0, 5e8)),
            (multiply(2_f64.powi(97), 0.0, 2_f64.powi(-127)), (0.0, 1.0)),
            (divide(2_f64.powi(97), 0.0, 2_f64.powi(127)), (0.0, 0.0)),
            (
                multiply(
                    2_f64.powi(97),
                    0.0,
                    (1.0 - 2_f64.powi(-40)) * 2_f64.powi(-97),
                ),
                (1.0, 0.0),
            ),
        ];
        for (result, expected) in results {
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn a_count_of_units_is_rounded_only_once() {
        assert_eq!(
            count(8_589_934_593.0, 512.0, 1_000_000_000),
            8_589_934_593_000_000_512.0
        );
        assert_eq!(count(1.0, 999_999_999.0, 1_000_000), 1_999_999.0);
        assert_eq!(count(1.0, 999_999_999.0, 1000), 1999.0);
        assert_eq!(count(1.0, 0.0, 600_000_000), 600_000_000.0);
        assert!(count(-1.0, 0.0, 1000).is_nan());
        let seconds = 2_f64.powi(53) - 1.0;
        assert_eq!(
            count(seconds, 999_999_999.0, 1000),
            9_007_199_254_740_991_999_u64 as f64
        );
    }

    #[test]
    fn what_is_no_duration_is_below_0_or_not_finite() {
        assert!(multiply(1.0, 0.0, -1.0).0 < 0.0);
        assert!(multiply(1.0, 0.0, -1e-20).0 < 0.0);
        assert!(divide(0.0, 1.0, -1e300).0 < 0.0);
        // Below what an `f64` can be, but a script gets 0 for it as for any other result below 0.
        for (seconds, nanoseconds) in [(0.0, 5e8), (4.0, 0.0)] {
            for (result, _) in [
                multiply(seconds, nanoseconds, -1e308),
                divide(seconds, nanoseconds, -1e-320),
            ] {
                assert!(result < 0.0 && result.is_finite());
            }
        }
        assert!(!divide(1.0, 0.0, 0.0).0.is_finite());
        assert!(!divide(1.0, 0.0, -0.0).0.is_finite());
        assert!(!divide(0.0, 1.0, -0.0).0.is_finite());
        assert!(multiply(0.0, 0.0, f64::INFINITY).0.is_nan());
        assert_eq!(multiply(f64::INFINITY, 0.0, 1.0).0, f64::INFINITY);
        assert_eq!(divide(f64::INFINITY, 0.0, 1.0).0, f64::INFINITY);
        assert!(multiply(9e15, 0.0, 9e15).0 > 9e15);
    }
}
