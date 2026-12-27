//! Finds where a script is.

use std::{
    ffi::{CStr, c_int},
    mem::MaybeUninit,
    slice,
};

use luau_sys::*;

/// The line that runs, as Luau puts it before an error, such as `file:12: `, or nothing: in `l`, or in what
/// that has resumed. Needs no memory of Luau's.
///
/// # Safety
/// `l` must be alive.
pub(crate) unsafe fn line_prefix(l: *mut lua_State) -> String {
    let mut found = Vec::new();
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
    String::from_utf8_lossy(&found).into_owned()
}

/// The lines that Lute shows with an error: the functions that the coroutine is in, or was in when it failed. Of a deep stack only the ends.
/// Luau's own `lua_debugtrace` writes to memory that all threads share.
///
/// # Safety
/// `l` must be alive.
pub(crate) unsafe fn stack_lines(l: *mut lua_State) -> Vec<u8> {
    const AT_EACH_END: c_int = 10;
    /// As in Luau. A name can be of any length.
    const MOST_BYTES: usize = 4095;

    // SAFETY: as above.
    let depth = unsafe { lua_stackdepth(l) };
    let skipped = depth - 2 * AT_EACH_END;
    let mut text = Vec::new();
    let mut level = 0;
    while level < depth
        && let Some(room @ 1..) = MOST_BYTES.checked_sub(text.len())
    {
        if skipped > 0 && level == AT_EACH_END {
            text.extend(format!("... (+{skipped} frames)\n").bytes());
            level += skipped;
        }
        // SAFETY: as above.
        text.extend(unsafe { stack_line(l, level, room) }.unwrap_or_default());
        level += 1;
    }
    text.truncate(MOST_BYTES);
    text
}

/// The line for the function at this level, or nothing if there is none. Of its name, only this many bytes are read. The rest comes on top, so the caller has to cut the text.
///
/// # Safety
/// `l` must be alive.
unsafe fn stack_line(l: *mut lua_State, level: c_int, most_bytes: usize) -> Option<Vec<u8>> {
    let mut function = MaybeUninit::<lua_Debug>::zeroed();
    // SAFETY: as in `function_at`. A name lives as long as its function, which is on the stack.
    unsafe {
        if lua_getinfo(l, level, c"sln".as_ptr(), function.as_mut_ptr()) == 0 {
            return None;
        }
        let function = function.assume_init_ref();
        let mut line = CStr::from_ptr(function.short_src).to_bytes().to_vec();
        if function.currentline > 0 {
            line.extend(format!(":{}", function.currentline).bytes());
        }
        if !function.name.is_null() {
            let is_in_name = |place: &usize| *function.name.add(*place) != 0;
            let length = (0..most_bytes).take_while(is_in_name).count();
            let name = slice::from_raw_parts(function.name.cast(), length);
            line.extend_from_slice(b" function ");
            line.extend_from_slice(name);
        }
        line.push(b'\n');
        Some(line)
    }
}

/// What `luaL_where` gives for the caller of the C function that this coroutine is in, but raises no error. Empty if it is in none that a script has called.
///
/// # Safety
/// `l` must be alive.
pub(crate) unsafe fn line_of_caller(l: *mut lua_State) -> Vec<u8> {
    // SAFETY: as above.
    match unsafe { function_at(l, 1) } {
        Some(Function::Luau { line }) => line,
        _ => Vec::new(),
    }
}

/// # Safety
/// `l` must be alive.
unsafe fn line_of(l: *mut lua_State) -> Option<Vec<u8>> {
    (0..)
        // SAFETY: as above.
        .map_while(|level| unsafe { function_at(l, level) })
        .find_map(|function| match function {
            Function::Luau { line } => Some(line),
            Function::LuauWithoutLines | Function::C => None,
        })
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

/// The function in C or Rust that `l` is in at the moment, if it is in one.
///
/// # Safety
/// `l` must be alive, with room for one value.
pub(crate) unsafe fn running_c_function(l: *mut lua_State) -> Option<lua_CFunction> {
    let mut function = MaybeUninit::<lua_Debug>::uninit();
    // SAFETY: as above. `f` only pushes the function, if there is one.
    unsafe {
        if lua_getinfo(l, 0, c"f".as_ptr(), function.as_mut_ptr()) == 0 {
            return None;
        }
        let function = lua_tocfunction(l, -1);
        lua_settop(l, -2);
        function
    }
}

enum Function {
    /// The line as `file:12: `. The name of a file can be any bytes.
    Luau { line: Vec<u8> },
    /// From source that a script has compiled with `debuglevel = 0`.
    LuauWithoutLines,
    /// Or Rust.
    C,
}

/// A function that `l` is in, from the one that runs at level 0 to the first one.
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
        // As for `luaL_where`, the place is the one of the caller if there is no line here.
        match function.currentline {
            ..0 => return Some(Function::C),
            0 => return Some(Function::LuauWithoutLines),
            1.. => {}
        }
        let mut line = CStr::from_ptr(function.short_src).to_bytes().to_vec();
        line.extend(format!(":{}: ", function.currentline).bytes());
        Some(Function::Luau { line })
    }
}
