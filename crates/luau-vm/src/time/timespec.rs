//! What Lute's `time` calculates with.
//!
//! Each function takes the steps of `lute/time/src/time.cpp` in Lute 1.0.0, in the same order, because each one rounds. The contract:
//!
//! - Where C++ defines the result of these steps, it is the same here. That goes for odd ones too: 1,000,000 microseconds are
//!   1,000,000,000 nanoseconds and no second, and a count that wraps around in a `uint64_t` does so here.
//! - Where C++ defines none, because a number has no room in an integer, there is none here, and scripts get an error. Only what is
//!   below 0, also far below it, is 0 where Lute has 0 for the numbers that do fit. So a division by -0 gives 0.
//! - Lute reads the arguments of `create` and `nanoseconds` as an `int`. Here they can be larger.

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
    pub const ZERO: Self = Self {
        seconds: 0,
        nanoseconds: 0,
    };

    /// `None` if there are too many. Neither can be below 0.
    pub fn new(seconds: f64, nanoseconds: f64) -> Option<Self> {
        let nanoseconds = to_integer(nanoseconds)?;
        let more_seconds = nanoseconds / NANOSECONDS_PER_SECOND;
        Some(Self {
            seconds: to_integer(seconds)?.checked_add(more_seconds)?,
            nanoseconds: (nanoseconds % NANOSECONDS_PER_SECOND) as i32,
        })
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
        let seconds = self.seconds.checked_add(other.seconds)?;
        // Neither has more than a second of them.
        let nanoseconds = i64::from(self.nanoseconds) + i64::from(other.nanoseconds);
        let carry = i64::from(nanoseconds >= NANOSECONDS_PER_SECOND);
        Some(Self {
            seconds: seconds.checked_add(carry)?,
            nanoseconds: (nanoseconds - carry * NANOSECONDS_PER_SECOND)
                .try_into()
                .ok()?,
        })
    }

    /// What is below 0 becomes 0, the seconds and the nanoseconds each for itself: 1 s - 2.5 s is 0.5 s.
    pub fn subtract(self, other: Self) -> Option<Self> {
        let seconds = self.seconds.checked_sub(other.seconds)?;
        let nanoseconds = i64::from(self.nanoseconds) - i64::from(other.nanoseconds);
        let borrow = i64::from(nanoseconds < 0);
        Some(Self {
            seconds: seconds.checked_sub(borrow)?.max(0),
            nanoseconds: (nanoseconds + borrow * NANOSECONDS_PER_SECOND)
                .max(0)
                .try_into()
                .ok()?,
        })
    }

    pub fn multiply(self, factor: f64) -> Option<Self> {
        Self::from_calculated(self.in_nanoseconds()? * factor)
    }

    pub fn divide(self, divisor: f64) -> Option<Self> {
        Self::from_calculated(self.in_nanoseconds()? / divisor)
    }

    fn from_calculated(nanoseconds: f64) -> Option<Self> {
        if nanoseconds < 0.0 {
            return Some(Self::ZERO);
        }
        to_integer(nanoseconds).map(Self::from_nanoseconds)
    }

    /// Lute has them in a `uint64_t`, so a duration below 0 is a very long one here.
    fn in_nanoseconds(self) -> Option<f64> {
        let nanoseconds = self.seconds.checked_mul(NANOSECONDS_PER_SECOND)?;
        let nanoseconds = nanoseconds.checked_add(self.nanoseconds.into())?;
        Some(nanoseconds.cast_unsigned() as f64)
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

    pub fn as_nanoseconds(self) -> f64 {
        self.seconds as f64 * NANOSECONDS_PER_SECOND as f64 + f64::from(self.nanoseconds)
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
        assert_eq!(timespec(-1, 0).multiply(-1.0), Some(Timespec::ZERO));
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
    }
}
