//! What Lute's `time` calculates with.
//!
//! Each function takes the steps of `lute/time/src/time.cpp` in Lute 1.0.0, in the same order, because each one rounds. The contract:
//!
//! - Where C++ defines the result of these steps, it is the same here. That goes for odd ones too: 1,000,000 microseconds are
//!   1,000,000,000 nanoseconds and no second, and a count that wraps around in a `uint64_t` does so here.
//! - Where C++ defines none, because a number has no room in the integer that Lute puts it in, there is none here, and scripts get an
//!   error. This has no exceptions, so each step uses the integers of Lute, also where larger ones would do.

use std::time::Duration;

/// Seconds, and nanoseconds on top of them. A time before another one has both below 0, unless one of them is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Timespec {
    seconds: i64,
    nanoseconds: i32,
}

const NANOSECONDS_PER_SECOND: i64 = 1_000_000_000;
const NANOSECONDS_PER_MICROSECOND: i32 = 1_000;
const NANOSECONDS_PER_MILLISECOND: i32 = 1_000_000;
const MICROSECONDS_PER_SECOND: f64 = 1e6;
const MILLISECONDS_PER_SECOND: f64 = 1e3;

impl Timespec {
    /// Neither can be below 0. Lute reads both as an `int`.
    pub fn new(seconds: i32, nanoseconds: i32) -> Self {
        let rest = Self::from_nanoseconds(nanoseconds.into());
        Self {
            seconds: i64::from(seconds) + rest.seconds,
            ..rest
        }
    }

    pub fn from_seconds(seconds: f64) -> Option<Self> {
        Some(Self {
            seconds: to_integer(seconds)?,
            nanoseconds: (seconds.fract() * NANOSECONDS_PER_SECOND as f64) as i32,
        })
    }

    pub fn from_milliseconds(milliseconds: f64) -> Option<Self> {
        const LIMIT: f64 = -(i64::MIN as f64) * 2.0;

        let nanoseconds = milliseconds * f64::from(NANOSECONDS_PER_MILLISECOND);
        let fits = (0.0..LIMIT).contains(&nanoseconds);
        fits.then(|| Self::from_nanoseconds((nanoseconds as u64).cast_signed()))
    }

    pub fn from_microseconds(microseconds: f64) -> Option<Self> {
        let (seconds, rest) = if microseconds > MICROSECONDS_PER_SECOND {
            (
                to_integer(microseconds / MICROSECONDS_PER_SECOND)?,
                microseconds % MICROSECONDS_PER_SECOND,
            )
        } else {
            (0, microseconds)
        };
        Some(Self {
            seconds,
            // There is room for 1,000,000 microseconds. NaN has none.
            nanoseconds: to_integer(rest * f64::from(NANOSECONDS_PER_MICROSECOND))? as i32,
        })
    }

    fn from_nanoseconds(nanoseconds: i64) -> Self {
        Self {
            seconds: nanoseconds / NANOSECONDS_PER_SECOND,
            nanoseconds: (nanoseconds % NANOSECONDS_PER_SECOND) as i32,
        }
    }

    pub fn add(self, other: Self) -> Option<Self> {
        let sum = Self {
            seconds: self.seconds.checked_add(other.seconds)?,
            nanoseconds: self.nanoseconds.checked_add(other.nanoseconds)?,
        };
        if i64::from(sum.nanoseconds) < NANOSECONDS_PER_SECOND {
            return Some(sum);
        }
        Some(Self {
            seconds: sum.seconds.checked_add(1)?,
            nanoseconds: sum.nanoseconds - NANOSECONDS_PER_SECOND as i32,
        })
    }

    /// What is below 0 becomes 0, the seconds and the nanoseconds each for itself: 1 s - 2.5 s is 0.5 s.
    pub fn subtract(self, other: Self) -> Option<Self> {
        let mut seconds = self.seconds.checked_sub(other.seconds)?;
        let mut nanoseconds = self.nanoseconds.checked_sub(other.nanoseconds)?;
        if nanoseconds < 0 {
            seconds = seconds.checked_sub(1)?;
            nanoseconds += NANOSECONDS_PER_SECOND as i32;
        }
        Some(Self {
            seconds: seconds.max(0),
            nanoseconds: nanoseconds.max(0),
        })
    }

    pub fn multiply(self, factor: f64) -> Option<Self> {
        Self::from_calculated(self.in_nanoseconds()? * factor)
    }

    pub fn divide(self, divisor: f64) -> Option<Self> {
        Self::from_calculated(self.in_nanoseconds()? / divisor)
    }

    /// As in [`subtract`](Self::subtract), what is below 0 becomes 0.
    fn from_calculated(nanoseconds: f64) -> Option<Self> {
        to_integer(nanoseconds).map(|nanoseconds| Self::from_nanoseconds(nanoseconds.max(0)))
    }

    /// Lute has them in a `uint64_t`, so a duration below 0 is a very long one here.
    fn in_nanoseconds(self) -> Option<f64> {
        let nanoseconds = self.whole_seconds_in_nanoseconds()?;
        let nanoseconds = nanoseconds.checked_add(self.nanoseconds.into())?;
        Some(nanoseconds.cast_unsigned() as f64)
    }

    fn whole_seconds_in_nanoseconds(self) -> Option<i64> {
        self.seconds.checked_mul(NANOSECONDS_PER_SECOND)
    }

    /// The seconds from `earlier` to this one. As in Lute, only the first 7 digits or so are right, which is what an `f32` holds.
    pub fn seconds_since(self, earlier: Self) -> f64 {
        let mut seconds = self.seconds - earlier.seconds;
        let mut nanoseconds = self.nanoseconds - earlier.nanoseconds;
        if nanoseconds < 0 {
            seconds -= 1;
            nanoseconds += NANOSECONDS_PER_SECOND as i32;
        }
        let seconds = seconds as f64 + f64::from(nanoseconds) / NANOSECONDS_PER_SECOND as f64;
        (seconds as f32).into()
    }

    pub fn seconds(self) -> i64 {
        self.seconds
    }

    pub fn subsec_nanoseconds(self) -> i32 {
        self.nanoseconds
    }

    pub fn subsec_microseconds(self) -> i32 {
        self.nanoseconds / NANOSECONDS_PER_MICROSECOND
    }

    pub fn subsec_milliseconds(self) -> i32 {
        self.nanoseconds / NANOSECONDS_PER_MILLISECOND
    }

    pub fn as_seconds(self) -> f64 {
        self.seconds as f64 + f64::from(self.nanoseconds) / NANOSECONDS_PER_SECOND as f64
    }

    pub fn as_milliseconds(self) -> f64 {
        self.seconds as f64 * MILLISECONDS_PER_SECOND + f64::from(self.subsec_milliseconds())
    }

    pub fn as_microseconds(self) -> f64 {
        self.seconds as f64 * MICROSECONDS_PER_SECOND + f64::from(self.subsec_microseconds())
    }

    pub fn as_nanoseconds(self) -> Option<f64> {
        let nanoseconds = self.whole_seconds_in_nanoseconds()? as f64;
        Some(nanoseconds + f64::from(self.nanoseconds))
    }

    /// Lute has only whole days and weeks, in an `int`.
    pub fn as_whole(self, seconds_per_unit: f64) -> Option<i32> {
        to_int(self.as_seconds() / seconds_per_unit)
    }
}

/// Without its fraction, as an `int` of C++. `None` if there is no room for it.
pub(super) fn to_int(number: f64) -> Option<i32> {
    to_integer(number)?.try_into().ok()
}

impl From<Duration> for Timespec {
    fn from(duration: Duration) -> Self {
        Self {
            seconds: duration.as_secs().cast_signed(),
            nanoseconds: duration.subsec_nanos().cast_signed(),
        }
    }
}

/// Without its fraction. `None` if there is no room for it.
fn to_integer(number: f64) -> Option<i64> {
    const LIMIT: f64 = -(i64::MIN as f64);

    (-LIMIT..LIMIT).contains(&number).then_some(number as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timespec(seconds: i64, nanoseconds: i32) -> Timespec {
        Timespec {
            seconds,
            nanoseconds,
        }
    }

    /// Scripts cannot get such ones from a clock when a test needs them. From the same steps in C++.
    #[test]
    fn the_time_between_two_instants_has_a_sign_and_the_digits_of_lute() {
        let (early, late) = (timespec(0, 123_456_789), timespec(100, 5));
        let ahead = late.seconds_since(early);
        assert_eq!(ahead, 99.876_541_137_695_31);
        assert_eq!(early.seconds_since(late), -ahead);
        let back = Timespec::from_seconds(-ahead).unwrap();
        assert_eq!(back, timespec(-99, -876_541_137));
        assert_eq!(back.as_seconds(), -99.876_541_137);
        assert_eq!(back.subsec_microseconds(), -876_541);
        // Lute's `uint64_t`.
        let long = Some(timespec(1_844_674_407, 270_955_264));
        assert_eq!(timespec(-1, 0).multiply(0.1), long);
        assert_eq!(timespec(-1, 0).multiply(-0.1), Some(timespec(0, 0)));
    }

    #[test]
    fn a_sum_has_every_digit_and_an_end_on_both_sides() {
        let sum = timespec(1 << 53, 500_000_000).add(timespec(1, 500_000_000));
        assert_eq!(sum, Some(timespec((1 << 53) + 2, 0)));
        for start in [timespec(1, 1), timespec(-1, 0), timespec(0, -999_999_999)] {
            let mut sum = start;
            let steps = (0..64).take_while(|_| match sum.add(sum) {
                Some(twice) => {
                    sum = twice;
                    true
                }
                None => false,
            });
            assert!(steps.count() < 64, "{start:?}");
        }
        let (least, most) = (timespec(i64::MIN, 0), timespec(i64::MAX, 999_999_999));
        assert_eq!(most.add(timespec(0, 1)), None);
        assert_eq!(least.add(timespec(-1, 0)), None);
        assert_eq!(least.subtract(most), None);
        assert_eq!(most.subtract(least), None);
        assert_eq!(most.multiply(0.5), None);
        // The nanoseconds of both are an `int`, also before the carry.
        assert_eq!(timespec(0, i32::MAX).add(timespec(0, 1)), None);
        assert_eq!(timespec(0, -2).subtract(timespec(0, i32::MAX)), None);
    }
}
