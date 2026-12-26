//! Finds where a script is.

use std::{
    ffi::{CStr, c_int},
    mem::MaybeUninit,
};

use luau_sys::*;

/// The line that runs, as Luau puts it before an error, such as `file:12: `, or nothing: in `l`, or in what
/// that has resumed. Needs no memory of Luau's.
///
/// # Safety
/// `l` must be alive.
pub(crate) unsafe fn line_prefix(l: *mut lua_State) -> String {
    let mut found = String::new();
    let mut seen = Vec::new();
    let mut running = Some(l);
    while let Some(l) = running {
        seen.push(l);
        // SAFETY: as above, and what `l` has resumed is alive for as long as that runs.
        unsafe {
            found = line_of(l).unwrap_or(found);
            running = resumed_by(l, &seen);
        }
    }
    found
}

/// # Safety
/// `l` must be alive.
unsafe fn line_of(l: *mut lua_State) -> Option<String> {
    let line = |function| match function {
        Function::Luau { line } => Some(line),
        Function::C => None,
    };
    // SAFETY: as above.
    let at = |level| unsafe { function_at(l, level) };
    if at(0).is_none() {
        // It has not started, or has ended. The first has its function below the arguments.
        // SAFETY: as above.
        return at(-unsafe { lua_gettop(l) }).and_then(line);
    }
    (0..).map_while(at).find_map(line)
}

/// The coroutine or module that `l` runs at the moment, if any. Luau does not say, but the function that
/// runs it is in C, and has it among its values. `seen` has those that wait for `l` itself.
///
/// # Safety
/// `l` must be alive.
unsafe fn resumed_by(l: *mut lua_State, seen: &[*mut lua_State]) -> Option<*mut lua_State> {
    // SAFETY: as above. The values of a function in C can be read, and an index without a value has none.
    unsafe {
        let Function::C = function_at(l, 0)? else {
            return None;
        };
        (1..=lua_gettop(l))
            .chain([FIRST_UPVALUE])
            .map(|index| lua_tothread(l, index))
            .filter(|other| !other.is_null() && !seen.contains(other))
            .find(|other| lua_costatus(l, *other) == LUA_CONOR)
    }
}

enum Function {
    /// The line as `file:12: `.
    Luau { line: String },
    /// Or Rust.
    C,
}

/// A function that `l` is in, from the one that runs at level 0 to the first one. Or, for a negative level, the one so far from the top of its stack.
///
/// # Safety
/// `l` must be alive.
unsafe fn function_at(l: *mut lua_State, level: c_int) -> Option<Function> {
    let mut function = MaybeUninit::<lua_Debug>::zeroed();
    // SAFETY: as above. `lua_getinfo` fills in what "s" and "l" stand for, or returns 0. All zeros are
    // valid. The name of the file can be in `function` itself, which does not move.
    unsafe {
        if lua_getinfo(l, level, c"sl".as_ptr(), function.as_mut_ptr()) == 0 {
            return None;
        }
        let function = function.assume_init_ref();
        // As `luaL_where` does: -1 is a function in C. 0 would be Luau code compiled without lines, which ours never is.
        if function.currentline <= 0 {
            return Some(Function::C);
        }
        let file = CStr::from_ptr(function.short_src).to_string_lossy();
        let line = format!("{file}:{}: ", function.currentline);
        Some(Function::Luau { line })
    }
}
