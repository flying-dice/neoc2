//! `u64` and `i64` in scripts, as values of types of their own.
//!
//! Each is a tagged light userdata: the value itself holds the 64 bits, and the tag says which type
//! it is. The bits are stored mixed, so that Luau spreads integers well when they are keys of a table.
//!
//! All light userdata share one metatable. A script can call what is in it with any arguments, but
//! cannot change it.

use std::{
    ffi::{CStr, c_int},
    fmt,
    ops::RangeInclusive,
    ptr,
};

use luau_sys::*;

use crate::{
    state::{NO_MEMORY, NativeFunction, Returned, State, c_function, set_function, try_text},
    tags,
};

/// The type of an [`Integer`]. Its number is the tag.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    U64 = tags::light::U64 as isize,
    I64 = tags::light::I64 as isize,
}

impl Kind {
    pub(crate) const ALL: [Self; 2] = [Self::U64, Self::I64];

    #[inline]
    pub(crate) fn range(self) -> RangeInclusive<i128> {
        match self {
            Self::U64 => u64::MIN.into()..=u64::MAX.into(),
            Self::I64 => i64::MIN.into()..=i64::MAX.into(),
        }
    }

    pub(crate) fn name(self) -> &'static CStr {
        match self {
            Self::U64 => c"u64",
            Self::I64 => c"i64",
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.name().to_string_lossy())
    }
}

/// A value in the range of its type.
#[derive(Clone, Copy)]
pub(crate) struct Integer {
    kind: Kind,
    value: i128,
}

impl Integer {
    #[inline]
    pub(crate) fn new(kind: Kind, value: i128) -> Option<Self> {
        let fits = kind.range().contains(&value);
        fits.then_some(Self { kind, value })
    }

    #[inline]
    pub(crate) fn kind(self) -> Kind {
        self.kind
    }

    #[inline]
    pub(crate) fn value(self) -> i128 {
        self.value
    }

    #[inline]
    pub(crate) fn from_stored(kind: Kind, stored: u64) -> Self {
        let bits = mix(stored);
        match kind {
            Kind::U64 => bits.into(),
            Kind::I64 => bits.cast_signed().into(),
        }
    }

    #[inline]
    pub(crate) fn stored(self) -> u64 {
        mix(self.value as u64)
    }
}

impl From<u64> for Integer {
    #[inline]
    fn from(value: u64) -> Self {
        Self {
            kind: Kind::U64,
            value: value.into(),
        }
    }
}

impl From<i64> for Integer {
    #[inline]
    fn from(value: i64) -> Self {
        Self {
            kind: Kind::I64,
            value: value.into(),
        }
    }
}

/// Luau places a light userdata in a table by its lower 32 bits. This puts the upper ones in there
/// too, or integers that differ only in those would all get one place. Doing it again undoes it.
#[inline]
fn mix(bits: u64) -> u64 {
    bits ^ (bits >> 32)
}

/// The whole number that this is, if it is one.
#[inline]
pub(crate) fn whole(number: f64) -> Option<i128> {
    /// 2^127. An `i128` holds every whole number below it.
    const LIMIT: f64 = -(i128::MIN as f64);
    (number.trunc() == number && number.abs() < LIMIT).then_some(number as i128)
}

/// Makes `u64` and `i64` known to the VM, unless they are.
///
/// # Safety
/// `l` must be running a protected call, and have room for a few values.
pub(crate) unsafe fn add_types(l: *mut lua_State) {
    // SAFETY: as above. Each index is of the metatable or the light userdata made here, and scripts
    // cannot reach the metatable before it is read-only.
    unsafe {
        let has_name = |kind: Kind| !lua_getlightuserdataname(l, kind as c_int).is_null();
        // Named last, so when both have a name, everything is there.
        if Kind::ALL.into_iter().all(has_name) {
            return;
        }
        lua_pushlightuserdatatagged(l, ptr::null_mut(), Kind::U64 as c_int);
        let methods = methods();
        lua_createtable(l, 0, methods.len() as c_int + 1);
        for (name, method) in methods {
            set_function(l, -2, name, method);
        }
        // Where Luau looks for `tonumber`.
        lua_pushvalue(l, -1);
        lua_setfield(l, -2, c"__index".as_ptr());
        lua_setreadonly(l, -1, 1);
        lua_setmetatable(l, -2);
        // Memory may have run out after the first. Luau does not allow a second name.
        for kind in Kind::ALL.into_iter().filter(|kind| !has_name(*kind)) {
            lua_setlightuserdataname(l, kind as c_int, kind.name().as_ptr());
        }
        lua_settop(l, -2); // the light userdata
    }
}

/// What scripts can do with an integer. Luau itself does `==`, and makes `<=` from `<`.
fn methods() -> [(&'static CStr, NativeFunction); 11] {
    [
        (c"__add", c_function(|state| calculate(state, "+", add))),
        (
            c"__sub",
            c_function(|state| calculate(state, "-", subtract)),
        ),
        (
            c"__mul",
            c_function(|state| calculate(state, "*", multiply)),
        ),
        (c"__div", c_function(|state| calculate(state, "/", divide))),
        (
            c"__idiv",
            c_function(|state| calculate(state, "//", floor_divide)),
        ),
        (c"__mod", c_function(|state| calculate(state, "%", modulo))),
        (c"__unm", c_function(negate)),
        (c"__lt", c_function(less_than)),
        (c"__concat", c_function(|state| state.return_joined())),
        (c"__tostring", c_function(to_text)),
        (c"tonumber", c_function(to_number)),
    ]
}

/// A result, or why there is none. One that does not fit an `i128` becomes the largest or smallest,
/// which is out of range for every [`Kind`] as well. The operands are above `i128::MIN`, which `whole` and
/// [`Integer`] see to, so that dividing one always fits.
type Calculated = Result<i128, &'static str>;

fn add(a: i128, b: i128) -> Calculated {
    Ok(a.saturating_add(b))
}

fn subtract(a: i128, b: i128) -> Calculated {
    Ok(a.saturating_sub(b))
}

fn multiply(a: i128, b: i128) -> Calculated {
    Ok(a.saturating_mul(b))
}

fn divide(a: i128, b: i128) -> Calculated {
    match modulo(a, b)? {
        0 => Ok(a / b),
        _ => Err("not a whole number, // rounds down"),
    }
}

/// Rounds down, as Luau does for numbers.
fn floor_divide(a: i128, b: i128) -> Calculated {
    let rounds_up = modulo(a, b)? != 0 && (a < 0) != (b < 0);
    Ok(a / b - i128::from(rounds_up))
}

/// Has the sign of `b`, as Luau does for numbers.
fn modulo(a: i128, b: i128) -> Calculated {
    let rest = a.checked_rem(b).ok_or("division by zero")?;
    let other_sign = rest != 0 && (rest < 0) != (b < 0);
    Ok(if other_sign { rest + b } else { rest })
}

fn calculate<'call>(
    state: State<'call>,
    operator: &str,
    operation: fn(i128, i128) -> Calculated,
) -> Returned<'call> {
    let refuse = |why: &str| -> ! {
        let (a, b) = (state.type_name(1), state.type_name(2));
        state.raise(format_args!("cannot calculate {a} {operator} {b}: {why}"))
    };
    let (a, b) = (state.integer(1), state.integer(2));
    let kind = match (a, b) {
        (Some(a), Some(b)) if a.kind != b.kind => refuse("one type expected"),
        (Some(integer), _) | (_, Some(integer)) => integer.kind,
        (None, None) => refuse("u64 or i64 expected"),
    };
    let value = |integer: Option<Integer>, argument| match integer {
        Some(integer) => integer.value,
        None => (state.number_only(argument).and_then(whole))
            .unwrap_or_else(|| refuse("whole number expected")),
    };
    let (a, b) = (value(a, 1), value(b, 2));

    match operation(a, b) {
        Ok(result) => {
            let attempt = format_args!("calculate {a} {operator} {b}");
            return_in_range(state, kind, result, attempt)
        }
        Err(why) => state.raise(format_args!("cannot calculate {a} {operator} {b}: {why}")),
    }
}

fn negate(state: State<'_>) -> Returned<'_> {
    let Integer { kind, value } = this(&state);
    return_in_range(state, kind, -value, format_args!("negate {value}"))
}

/// `attempt` says what gave the value.
fn return_in_range(
    state: State<'_>,
    kind: Kind,
    value: i128,
    attempt: impl fmt::Display,
) -> Returned<'_> {
    let Some(integer) = Integer::new(kind, value) else {
        state.raise(format_args!("cannot {attempt}: out of range for {kind}"))
    };
    state.return_integer(integer)
}

fn less_than(state: State<'_>) -> Returned<'_> {
    match (state.integer(1), state.integer(2)) {
        (Some(a), Some(b)) if a.kind == b.kind => state.return_boolean(a.value < b.value),
        // Luau asks for `b < a` when it needs `a <= b`, so the order is not known here.
        _ => {
            let (a, b) = (state.type_name(1), state.type_name(2));
            state.raise(format_args!("cannot compare {a} with {b}"))
        }
    }
}

fn to_text(state: State<'_>) -> Returned<'_> {
    let text = match state.integer(1) {
        Some(integer) => try_text(integer.value).unwrap_or_else(|| state.raise(NO_MEMORY)),
        // All light userdata share this metatable, also those that are no integers, such as the keys of the locals in a tree of `@lute/luau`.
        None => (state.text_of_light_userdata(1)).unwrap_or_else(|| refuse_this(&state)),
    };
    state.return_text(text.as_bytes())
}

fn to_number(state: State<'_>) -> Returned<'_> {
    let value = this(&state).value;
    let number = value as f64;
    if whole(number) != Some(value) {
        state.raise(format_args!("a number cannot hold every digit of {value}"))
    }
    state.return_number(number)
}

/// The integer that a method was called on.
fn this(state: &State<'_>) -> Integer {
    (state.integer(1)).unwrap_or_else(|| refuse_this(state))
}

fn refuse_this(state: &State<'_>) -> ! {
    state.refuse_type(1, c"u64 or i64")
}
