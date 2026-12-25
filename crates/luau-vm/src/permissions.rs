//! What scripts may reach outside of the VM. The host says which permissions they have, and which ones each
//! function of a module needs.

use std::{
    ffi::{CStr, c_int},
    str::FromStr,
};

use luau_sys::*;

use crate::state::{abort_on_panic, raise, text_at};

/// What a script needs to be allowed for some functions.
///
/// These say what a function is for, and are no sandbox: a script that may write files or start programs can
/// use that to get everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Read files and folders, or ask whether they are there.
    Read,
    /// Create, change and delete files and folders.
    Write,
    /// Connect to others, or let others connect. This includes asking for the address of a name.
    Network,
    /// Read or change environment variables.
    Environment,
    /// Start other programs, or control them.
    Programs,
    /// Everything, also what no other permission is for.
    All,
}

impl Permission {
    pub const EVERY: [Self; 6] = [
        Self::Read,
        Self::Write,
        Self::Network,
        Self::Environment,
        Self::Programs,
        Self::All,
    ];

    /// The name that people give it by, which [`str::parse`] reads.
    pub fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Network => "network",
            Self::Environment => "environment",
            Self::Programs => "programs",
            Self::All => "all",
        }
    }
}

/// The error says which name is wrong, and which ones there are.
impl FromStr for Permission {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        let mut every = Self::EVERY.into_iter();
        every
            .find(|permission| permission.name() == name)
            .ok_or_else(|| {
                let names = Self::EVERY.map(Self::name).join(", ");
                format!("there is no permission `{name}`, only: {names}")
            })
    }
}

/// What the scripts of one VM may reach. A panic in one of the functions ends the process.
pub struct Permissions {
    pub allowed: Vec<Permission>,
    /// What a script needs to call a function of a module, all of them together. The function comes as the names by
    /// which a script finds it, such as `["@rust/std", "fs", "read_to_string"]`. Return `None` for one that you do not
    /// know: then it needs [`Permission::All`]. Return `Some(&[])` for one that reaches nothing outside of the script, or that
    /// tells what you let every script know, such as the current folder.
    ///
    /// Nothing checks what you say here. Think of everything that the function calls: one that only looks whether
    /// a file is there reads the disk.
    pub needed_for: fn(function: &[&str]) -> Option<&'static [Permission]>,
    /// What an error tells the reader to do, from the names of the missing permissions, such as `read,write`.
    /// Called for each function that scripts do not get, when one loads its module, and with `all` when one may not load a
    /// native library.
    pub how_to_allow: fn(missing: &str) -> String,
}

impl Permissions {
    /// For scripts that you trust as your own program: they get every function.
    pub fn everything() -> Self {
        Self {
            allowed: vec![Permission::All],
            needed_for: |_| None,
            how_to_allow: |missing| format!("It is not allowed: {missing}"),
        }
    }

    /// The names of what is needed but not allowed, with commas between them. `None` if nothing is missing.
    fn missing(&self, needed: &[Permission]) -> Option<String> {
        if self.allowed.contains(&Permission::All) {
            return None;
        }
        let missing = needed.iter().filter(|need| !self.allowed.contains(need));
        let names: Vec<_> = missing.map(|permission| permission.name()).collect();
        (!names.is_empty()).then(|| names.join(","))
    }

    /// Why scripts cannot load a library, or `None` if they can.
    pub(crate) fn denial_of_native_code(&self) -> Option<String> {
        let missing = self.missing(&[Permission::All])?;
        let how_to_allow = (self.how_to_allow)(&missing);
        Some(format!("it needs a permission. {how_to_allow}"))
    }

    /// Why scripts do not get the function with these names, or `None` if they do. A function whose names are not
    /// UTF-8 is one that the host cannot know.
    pub(crate) fn denial(&self, function: &[&CStr]) -> Option<String> {
        let names: Option<Vec<_>> = function.iter().map(|name| name.to_str().ok()).collect();
        let needed = names.and_then(|names| (self.needed_for)(&names));
        let missing = self.missing(needed.unwrap_or(&[Permission::All]))?;
        let name = function.last()?.to_string_lossy();
        let how_to_allow = (self.how_to_allow)(&missing);
        Some(format!("'{name}' needs a permission. {how_to_allow}"))
    }
}

/// Pushes a function that only raises the denial, for a script that calls it. So a module that has it still loads.
///
/// # Safety
/// `l` must be running a protected call, with room for two values.
pub(crate) unsafe fn push_denied(l: *mut lua_State, denial: &str) {
    // SAFETY: as above. Luau copies the text.
    unsafe {
        lua_pushlstring(l, denial.as_ptr().cast(), denial.len());
        lua_pushcclosurek(l, Some(deny), c"denied".as_ptr(), 1, None);
    }
}

/// # Safety
/// Only for Luau, as the function that `push_denied` makes.
unsafe extern "C-unwind" fn deny(l: *mut lua_State) -> c_int {
    /// Enough to find the script behind a library. Without a limit, a function that calls itself fills the error.
    const MOST_CALLERS: c_int = 10;

    abort_on_panic(|| {
        // SAFETY: the call is running, and has room for these few values. Its first upvalue is a text.
        unsafe {
            let mut message = text_at(l, FIRST_UPVALUE);
            // A module between this and the script, such as one of a library, says nothing about the script. So
            // the error names the callers too. `raise` names the first one. A coroutine and a file that is loading run
            // in a thread of their own, and the callers end there.
            for level in 2..2 + MOST_CALLERS {
                luaL_where(l, level);
                let place = text_at(l, -1);
                lua_settop(l, -2);
                // Empty for a function in C, and behind the last caller.
                if let Some(place) = place.strip_suffix(": ") {
                    message += &format!("\n  called from {place}");
                }
            }
            raise(l, &message)
        }
    })
}
