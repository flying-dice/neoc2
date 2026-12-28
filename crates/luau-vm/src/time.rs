//! Lute's `time`: its durations and instants are userdata with a [`Timespec`] in them. What scripts can do with one is all here.

use std::ffi::{CStr, c_int};

use luau_sys::*;

use crate::{
    state::{NativeFunction, Returned, State, c_function},
    tags,
    vm::Offer,
};

pub(crate) use timespec::Timespec;
use timespec::{to_int, to_integer};

mod timespec;

const SECONDS_PER_MINUTE: f64 = 60.0;
const SECONDS_PER_HOUR: f64 = 60.0 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: f64 = 24.0 * SECONDS_PER_HOUR;
const SECONDS_PER_WEEK: f64 = 7.0 * SECONDS_PER_DAY;

const NEGATIVE: &str = "duration cannot be negative";
const TOO_LARGE: &str = "duration is too large";

/// Both have the same in them.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Duration,
    Instant,
}

impl Kind {
    fn tag(self) -> c_int {
        match self {
            Self::Duration => tags::userdata::DURATION,
            Self::Instant => tags::userdata::INSTANT,
        }
    }

    fn name(self) -> &'static CStr {
        match self {
            Self::Duration => c"duration",
            Self::Instant => c"instant",
        }
    }
}

/// The functions of Lute's `time`, with those of its `duration` next to them. For a [`Module`](crate::Module).
///
/// - `now()` gives an instant, and `since(instant)` the seconds from then until now.
/// - `create(seconds, nanoseconds)`, and one for each unit, such as `minutes(count)`, give a duration.
///   [`task_functions`](crate::task_functions) take one for a time.
/// - `since_1970(seconds, nanoseconds)` gives the duration that `@lute/fs` has for the time of a file. Its seconds can be below 0 and have more
///   than 32 bits, which no function of Lute makes.
pub fn time_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![
        offer(
            c"now",
            c_function(|state| state.return_timespec(Kind::Instant, now())),
        ),
        offer(c"since", c_function(seconds_since_first_argument)),
        offer(c"create", c_function(create)),
        offer(c"since_1970", c_function(since_1970)),
        offer(
            c"nanoseconds",
            c_function(|state| match to_int(state.number(1)) {
                Some(..0) => state.raise(NEGATIVE),
                count => return_duration(state, count.map(|count| Timespec::new(0, count))),
            }),
        ),
        offer(
            c"microseconds",
            c_function(|state| return_first_count(state, Timespec::from_microseconds)),
        ),
        offer(
            c"milliseconds",
            c_function(|state| return_first_count(state, Timespec::from_milliseconds)),
        ),
        offer(
            c"seconds",
            c_function(|state| return_first_count(state, Timespec::from_seconds)),
        ),
        offer(
            c"minutes",
            c_function(|state| return_units(state, SECONDS_PER_MINUTE)),
        ),
        offer(
            c"hours",
            c_function(|state| return_units(state, SECONDS_PER_HOUR)),
        ),
        offer(
            c"days",
            c_function(|state| return_units(state, SECONDS_PER_DAY)),
        ),
        offer(
            c"weeks",
            c_function(|state| return_units(state, SECONDS_PER_WEEK)),
        ),
    ]
}

/// On a clock that never goes back, the one of Lute. Scripts only see how far two of them are apart.
#[cfg(not(target_os = "macos"))]
fn now() -> Timespec {
    use std::{sync::LazyLock, time::Instant};

    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);

    let first_call = *FIRST_CALL;
    let time = first_call.elapsed();
    Timespec::of_clock(
        time.as_secs().cast_signed(),
        time.subsec_nanos().cast_signed(),
    )
}

/// The same. Here `Instant` has another clock, which stands still while the computer sleeps.
#[cfg(target_os = "macos")]
fn now() -> Timespec {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Timespec::of_clock(time.tv_sec, time.tv_nsec as i32)
}

fn create(state: State<'_>) -> Returned<'_> {
    let (seconds, nanoseconds) = (to_int(state.number(1)), to_int(state.number(2)));
    let duration = match (seconds, nanoseconds) {
        (Some(..0), Some(_)) | (Some(_), Some(..0)) => {
            state.raise("duration components cannot be negative")
        }
        (Some(seconds), Some(nanoseconds)) => Some(Timespec::new(seconds, nanoseconds)),
        _ => None,
    };
    return_duration(state, duration)
}

fn since_1970(state: State<'_>) -> Returned<'_> {
    let duration = match (to_integer(state.number(1)), to_int(state.number(2))) {
        (Some(seconds), Some(nanoseconds @ 0..=999_999_999)) => {
            Some(Timespec::of_clock(seconds, nanoseconds))
        }
        _ => None,
    };
    return_duration(state, duration)
}

fn return_first_count(state: State<'_>, from: impl Fn(f64) -> Option<Timespec>) -> Returned<'_> {
    let count = state.number(1);
    if count < 0.0 {
        state.raise(NEGATIVE)
    }
    return_duration(state, from(count))
}

fn return_units(state: State<'_>, seconds_per_unit: f64) -> Returned<'_> {
    return_first_count(state, |count| {
        Timespec::from_seconds(count * seconds_per_unit)
    })
}

fn return_duration(state: State<'_>, duration: Option<Timespec>) -> Returned<'_> {
    match duration {
        Some(duration) => state.return_timespec(Kind::Duration, duration),
        None => state.raise(TOO_LARGE),
    }
}

fn duration(state: &State<'_>, argument: c_int) -> Timespec {
    timespec(state, Kind::Duration, argument)
}

fn instant(state: &State<'_>, argument: c_int) -> Timespec {
    timespec(state, Kind::Instant, argument)
}

/// Raises an error if the argument is something else.
fn timespec(state: &State<'_>, kind: Kind, argument: c_int) -> Timespec {
    (state.timespec(kind, argument)).unwrap_or_else(|| state.refuse_type(argument, kind.name()))
}

fn seconds_since_first_argument(state: State<'_>) -> Returned<'_> {
    let seconds = now().seconds_since(instant(&state, 1));
    state.return_number(seconds)
}

/// The name in the metatable, the one in errors, and the function.
type Method = (&'static CStr, &'static CStr, NativeFunction);

/// What a number says about a duration, or nothing if Lute has no room for it.
macro_rules! reading {
    ($name:literal, $full_name:literal, $read:expr) => {
        (
            $name,
            $full_name,
            c_function(|state| {
                let read: fn(Timespec) -> Option<f64> = $read;
                match read(duration(&state, 1)) {
                    Some(number) => state.return_number(number),
                    None => state.raise(TOO_LARGE),
                }
            }),
        )
    };
}

fn duration_methods() -> Vec<Method> {
    vec![
        reading!(
            c"toNanoseconds",
            c"Duration__toNanoseconds",
            Timespec::as_nanoseconds
        ),
        reading!(c"toMicroseconds", c"Duration__toMicroseconds", |duration| {
            Some(duration.as_microseconds())
        }),
        reading!(c"toMilliseconds", c"Duration__toMilliseconds", |duration| {
            Some(duration.as_milliseconds())
        }),
        reading!(c"toSeconds", c"Duration__toSeconds", |duration| {
            Some(duration.as_seconds())
        }),
        reading!(c"toMinutes", c"Duration__toMinutes", |duration| {
            Some(duration.as_seconds() / SECONDS_PER_MINUTE)
        }),
        reading!(c"toHours", c"Duration__toHours", |duration| {
            Some(duration.as_seconds() / SECONDS_PER_HOUR)
        }),
        reading!(c"toDays", c"Duration__toDays", |duration| {
            duration.as_whole(SECONDS_PER_DAY).map(f64::from)
        }),
        reading!(c"toWeeks", c"Duration__toWeeks", |duration| {
            duration.as_whole(SECONDS_PER_WEEK).map(f64::from)
        }),
        reading!(c"subsecnanos", c"Duration__subsecnanos", |duration| {
            Some(duration.subsec_nanoseconds().into())
        }),
        reading!(c"subsecmicros", c"Duration__subsecmicros", |duration| {
            Some(duration.subsec_microseconds().into())
        }),
        reading!(c"subsecmillis", c"Duration__subsecmillis", |duration| {
            Some(duration.subsec_milliseconds().into())
        }),
    ]
}

/// Whether two values of a type are in this order.
macro_rules! comparison {
    ($name:literal, $full_name:literal, $read:ident, $operator:tt) => {
        (
            $name,
            $full_name,
            c_function(|state| {
                let is_so = $read(&state, 1) $operator $read(&state, 2);
                state.return_boolean(is_so)
            }),
        )
    };
}

fn duration_metamethods() -> Vec<Method> {
    vec![
        (
            c"__tostring",
            c"Duration__tostring",
            c_function(|state| {
                let duration = duration(&state, 1);
                let (seconds, nanoseconds) = (duration.seconds(), duration.subsec_nanoseconds());
                state.return_text(format!("{seconds}.{nanoseconds:09}").as_bytes())
            }),
        ),
        (
            c"__add",
            c"Duration__add",
            c_function(|state| {
                let sum = duration(&state, 1).add(duration(&state, 2));
                return_duration(state, sum)
            }),
        ),
        (
            c"__sub",
            c"Duration__sub",
            c_function(|state| {
                let rest = duration(&state, 1).subtract(duration(&state, 2));
                return_duration(state, rest)
            }),
        ),
        (
            c"__mul",
            c"Duration__mul",
            c_function(|state| {
                let product = duration(&state, 1).multiply(state.number(2));
                return_duration(state, product)
            }),
        ),
        (
            c"__div",
            c"Duration__div",
            c_function(|state| {
                let part = duration(&state, 1).divide(state.number(2));
                return_duration(state, part)
            }),
        ),
        comparison!(c"__eq", c"Duration__eq", duration, ==),
        comparison!(c"__lt", c"Duration__lt", duration, <),
        comparison!(c"__le", c"Duration__le", duration, <=),
    ]
}

fn instant_metamethods() -> Vec<Method> {
    vec![
        (
            c"__sub",
            c"Instant__sub",
            c_function(|state| {
                let seconds = instant(&state, 1).seconds_since(instant(&state, 2));
                return_duration(state, Timespec::from_seconds(seconds))
            }),
        ),
        comparison!(c"__eq", c"Instant__eq", instant, ==),
        comparison!(c"__lt", c"Instant__lt", instant, <),
        comparison!(c"__le", c"Instant__le", instant, <=),
    ]
}

/// The seconds of a duration, or nothing if this is something else.
///
/// # Safety
/// `l` must be running a call, and the index must be one that Luau allows.
pub(crate) unsafe fn seconds_of_duration(l: *mut lua_State, index: c_int) -> Option<f64> {
    // SAFETY: as above.
    unsafe { read(l, index, Kind::Duration) }.map(Timespec::as_seconds)
}

/// # Safety
/// `l` must be running a call, and the index must be one that Luau allows.
pub(crate) unsafe fn read(l: *mut lua_State, index: c_int, kind: Kind) -> Option<Timespec> {
    // SAFETY: as above. Only `push` makes userdata with these tags, so it points to what that has written, or is null.
    unsafe {
        lua_touserdatatagged(l, index, kind.tag())
            .cast::<Timespec>()
            .as_ref()
    }
    .copied()
}

/// # Safety
/// `l` must be running a call, with room for a few values.
pub(crate) unsafe fn push(l: *mut lua_State, kind: Kind, value: Timespec) {
    // SAFETY: as above. The metatable is there before what needs it, and Luau aligns the memory for any type of C.
    unsafe {
        lua_getuserdatametatable(l, kind.tag());
        let is_there = lua_type(l, -1) != LUA_TNIL;
        lua_settop(l, -2);
        if !is_there {
            add_metatable(l, kind);
        }
        lua_newuserdatataggedwithmetatable(l, size_of::<Timespec>(), kind.tag())
            .cast::<Timespec>()
            .write(value);
    }
}

/// # Safety
/// As for [`push`], and the kind must have no metatable yet.
#[cold]
unsafe fn add_metatable(l: *mut lua_State, kind: Kind) {
    let (metamethods, methods) = match kind {
        Kind::Duration => (duration_metamethods(), duration_methods()),
        Kind::Instant => {
            let elapsed = c_function(seconds_since_first_argument);
            let methods = vec![(c"elapsed", c"Instant__elapsed", elapsed)];
            (instant_metamethods(), methods)
        }
    };
    // SAFETY: as above. Each index is of a table made here, and scripts can reach neither before it is read-only.
    unsafe {
        lua_createtable(l, 0, metamethods.len() as c_int + 3);
        add_methods(l, metamethods);
        lua_pushstring(l, kind.name().as_ptr());
        lua_setfield(l, -2, c"__type".as_ptr());
        lua_pushstring(l, c"The metatable is locked".as_ptr());
        lua_setfield(l, -2, c"__metatable".as_ptr());
        lua_createtable(l, 0, methods.len() as c_int);
        add_methods(l, methods);
        lua_setreadonly(l, -1, 1);
        lua_setfield(l, -2, c"__index".as_ptr());
        lua_setreadonly(l, -1, 1);
        lua_setuserdatametatable(l, kind.tag());
    }
}

/// Sets them in the table on top of the stack.
///
/// # Safety
/// As for [`push`], with a table on top.
unsafe fn add_methods(l: *mut lua_State, methods: Vec<Method>) {
    for (name, full_name, function) in methods {
        // SAFETY: as above. `c_function` makes one that is sound to call from any script.
        unsafe {
            lua_pushcclosurek(
                l,
                Some(function.call),
                full_name.as_ptr(),
                0,
                function.resume,
            );
            lua_setfield(l, -2, name.as_ptr());
        }
    }
}
