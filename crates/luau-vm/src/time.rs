//! Lute's `time`: its durations and instants are userdata with a [`Timespec`] in them. What scripts can do with one is all here.

use std::{
    ffi::{CStr, c_int},
    sync::LazyLock,
    time::Instant,
};

use luau_sys::*;

use crate::{
    state::{NativeFunction, Returned, State, c_function},
    tags::userdata::{DURATION, INSTANT},
    vm::Offer,
};

pub(crate) use timespec::Timespec;

mod timespec;

const SECONDS_PER_MINUTE: f64 = 60.0;
const SECONDS_PER_HOUR: f64 = 60.0 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: f64 = 24.0 * SECONDS_PER_HOUR;
const SECONDS_PER_WEEK: f64 = 7.0 * SECONDS_PER_DAY;

const TOO_LARGE: &str = "duration is too large";

/// The functions of Lute's `time`, with those of its `duration` next to them. For a [`Module`](crate::Module).
///
/// - `now()` gives an instant, and `since(instant)` the seconds from then until now.
/// - `create(seconds, nanoseconds)`, and one for each unit, such as `minutes(count)`, give a duration.
///   [`task_functions`](crate::task_functions) take one for a time.
pub fn time_functions() -> Vec<Offer> {
    // SAFETY: `c_function` makes one that is sound to call from any script.
    let offer = |name, function| unsafe { Offer::without_integers(name, function) };
    vec![
        offer(
            c"now",
            c_function(|state| state.return_timespec(INSTANT, now())),
        ),
        offer(c"since", c_function(seconds_since_first_argument)),
        offer(c"create", c_function(create)),
        offer(
            c"nanoseconds",
            c_function(|state| {
                let count = state.number(1).trunc();
                return_count(state, count, |count| Timespec::new(0.0, count))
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

/// On a clock that never goes back. Scripts only see how far two of them are apart.
fn now() -> Timespec {
    static FIRST_CALL: LazyLock<Instant> = LazyLock::new(Instant::now);

    let first_call = *FIRST_CALL;
    let time = first_call.elapsed();
    Timespec::new(time.as_secs() as f64, time.subsec_nanos().into()).unwrap_or(Timespec::ZERO)
}

fn create(state: State<'_>) -> Returned<'_> {
    let (seconds, nanoseconds) = (state.number(1).trunc(), state.number(2).trunc());
    if seconds < 0.0 || nanoseconds < 0.0 {
        state.raise("duration components cannot be negative")
    }
    return_duration(state, Timespec::new(seconds, nanoseconds))
}

fn return_first_count(state: State<'_>, from: fn(f64) -> Option<Timespec>) -> Returned<'_> {
    let count = state.number(1);
    return_count(state, count, from)
}

fn return_units(state: State<'_>, seconds_per_unit: f64) -> Returned<'_> {
    let count = state.number(1);
    return_count(state, count, |count| {
        Timespec::from_seconds(count * seconds_per_unit)
    })
}

fn return_count(
    state: State<'_>,
    count: f64,
    from: impl Fn(f64) -> Option<Timespec>,
) -> Returned<'_> {
    if count < 0.0 {
        state.raise("duration cannot be negative")
    }
    return_duration(state, from(count))
}

fn return_duration(state: State<'_>, duration: Option<Timespec>) -> Returned<'_> {
    match duration {
        Some(duration) => state.return_timespec(DURATION, duration),
        None => state.raise(TOO_LARGE),
    }
}

fn duration(state: &State<'_>, argument: c_int) -> Timespec {
    timespec(state, DURATION, argument)
}

fn instant(state: &State<'_>, argument: c_int) -> Timespec {
    timespec(state, INSTANT, argument)
}

/// Raises an error if the argument is something else.
fn timespec(state: &State<'_>, tag: c_int, argument: c_int) -> Timespec {
    let expected = if tag == DURATION {
        c"duration"
    } else {
        c"instant"
    };
    (state.timespec(tag, argument)).unwrap_or_else(|| state.refuse_type(argument, expected))
}

fn seconds_since_first_argument(state: State<'_>) -> Returned<'_> {
    let seconds = now().seconds_since(instant(&state, 1));
    state.return_number(seconds)
}

/// The name in the metatable, the one in errors, and the function.
type Method = (&'static CStr, &'static CStr, NativeFunction);

/// What a number says about a duration.
macro_rules! reading {
    ($name:literal, $full_name:literal, $read:expr) => {
        (
            $name,
            $full_name,
            c_function(|state| {
                let read: fn(Timespec) -> f64 = $read;
                let number = read(duration(&state, 1));
                state.return_number(number)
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
        reading!(
            c"toMicroseconds",
            c"Duration__toMicroseconds",
            Timespec::as_microseconds
        ),
        reading!(
            c"toMilliseconds",
            c"Duration__toMilliseconds",
            Timespec::as_milliseconds
        ),
        reading!(c"toSeconds", c"Duration__toSeconds", Timespec::as_seconds),
        reading!(c"toMinutes", c"Duration__toMinutes", |duration| {
            duration.as_seconds() / SECONDS_PER_MINUTE
        }),
        reading!(c"toHours", c"Duration__toHours", |duration| {
            duration.as_seconds() / SECONDS_PER_HOUR
        }),
        // Lute has only whole days and weeks.
        reading!(c"toDays", c"Duration__toDays", |duration| {
            whole(duration.as_seconds() / SECONDS_PER_DAY)
        }),
        reading!(c"toWeeks", c"Duration__toWeeks", |duration| {
            whole(duration.as_seconds() / SECONDS_PER_WEEK)
        }),
        reading!(c"subsecnanos", c"Duration__subsecnanos", |duration| {
            duration.subsec_nanoseconds().into()
        }),
        reading!(c"subsecmicros", c"Duration__subsecmicros", |duration| {
            duration.subsec_microseconds().into()
        }),
        reading!(c"subsecmillis", c"Duration__subsecmillis", |duration| {
            duration.subsec_milliseconds().into()
        }),
    ]
}

/// Without its fraction, and never -0.
fn whole(number: f64) -> f64 {
    number.trunc() + 0.0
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
        (
            c"__eq",
            c"Duration__eq",
            c_function(|state| {
                let is_equal = duration(&state, 1) == duration(&state, 2);
                state.return_boolean(is_equal)
            }),
        ),
        (
            c"__lt",
            c"Duration__lt",
            c_function(|state| {
                let is_less = duration(&state, 1) < duration(&state, 2);
                state.return_boolean(is_less)
            }),
        ),
        (
            c"__le",
            c"Duration__le",
            c_function(|state| {
                let is_no_more = duration(&state, 1) <= duration(&state, 2);
                state.return_boolean(is_no_more)
            }),
        ),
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
        (
            c"__eq",
            c"Instant__eq",
            c_function(|state| {
                let is_equal = instant(&state, 1) == instant(&state, 2);
                state.return_boolean(is_equal)
            }),
        ),
        (
            c"__lt",
            c"Instant__lt",
            c_function(|state| {
                let is_less = instant(&state, 1) < instant(&state, 2);
                state.return_boolean(is_less)
            }),
        ),
        (
            c"__le",
            c"Instant__le",
            c_function(|state| {
                let is_no_more = instant(&state, 1) <= instant(&state, 2);
                state.return_boolean(is_no_more)
            }),
        ),
    ]
}

/// The seconds of a duration, or nothing if this is something else.
///
/// # Safety
/// `l` must be running a call, and the index must be one that Luau allows.
pub(crate) unsafe fn seconds_of_duration(l: *mut lua_State, index: c_int) -> Option<f64> {
    // SAFETY: as above.
    unsafe { read(l, index, DURATION) }.map(Timespec::as_seconds)
}

/// # Safety
/// `l` must be running a call, and the index must be one that Luau allows. The tag must be one of the two.
pub(crate) unsafe fn read(l: *mut lua_State, index: c_int, tag: c_int) -> Option<Timespec> {
    // SAFETY: as above. Only `push` makes userdata with these tags, so it points to what that has written, or is null.
    unsafe {
        lua_touserdatatagged(l, index, tag)
            .cast::<Timespec>()
            .as_ref()
    }
    .copied()
}

/// # Safety
/// `l` must be running a call, with room for a few values. The tag must be one of the two.
pub(crate) unsafe fn push(l: *mut lua_State, tag: c_int, value: Timespec) {
    // SAFETY: as above. The metatable is there before what needs it, and Luau aligns the memory for any type of C.
    unsafe {
        lua_getuserdatametatable(l, tag);
        let is_there = lua_type(l, -1) != LUA_TNIL;
        lua_settop(l, -2);
        if !is_there {
            add_metatable(l, tag);
        }
        lua_newuserdatataggedwithmetatable(l, size_of::<Timespec>(), tag)
            .cast::<Timespec>()
            .write(value);
    }
}

/// # Safety
/// As for [`push`], and the tag must have no metatable yet.
#[cold]
unsafe fn add_metatable(l: *mut lua_State, tag: c_int) {
    let (name, metamethods, methods) = if tag == DURATION {
        (c"duration", duration_metamethods(), duration_methods())
    } else {
        let elapsed = c_function(seconds_since_first_argument);
        let methods = vec![(c"elapsed", c"Instant__elapsed", elapsed)];
        (c"instant", instant_metamethods(), methods)
    };
    // SAFETY: as above. Each index is of a table made here, and scripts can reach neither before it is read-only.
    unsafe {
        lua_createtable(l, 0, metamethods.len() as c_int + 3);
        add_methods(l, metamethods);
        lua_pushstring(l, name.as_ptr());
        lua_setfield(l, -2, c"__type".as_ptr());
        lua_pushstring(l, c"The metatable is locked".as_ptr());
        lua_setfield(l, -2, c"__metatable".as_ptr());
        lua_createtable(l, 0, methods.len() as c_int);
        add_methods(l, methods);
        lua_setreadonly(l, -1, 1);
        lua_setfield(l, -2, c"__index".as_ptr());
        lua_setreadonly(l, -1, 1);
        lua_setuserdatametatable(l, tag);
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
