//! What scripts may reach outside of the VM. The host says which permissions they have, and each [`Offer`] which
//! ones it needs.
//!
//! [`Offer`]: crate::Offer

use std::{ffi::c_int, str::FromStr};

use luau_sys::*;

use crate::{
    state::{abort_on_panic, raise, text_at},
    vm::Offer,
};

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

/// What the scripts of one VM may reach.
pub struct Permissions {
    pub allowed: Vec<Permission>,
    /// What an error tells the reader to do, from the names of the missing permissions, such as `read,write`.
    pub how_to_allow: fn(missing: &str) -> String,
}

impl Permissions {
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
    pub(crate) fn refusal_of_native_code(&self) -> Option<String> {
        let missing = self.missing(&[Permission::All])?;
        let how_to_allow = (self.how_to_allow)(&missing);
        Some(format!("it needs a permission. {how_to_allow}"))
    }

    /// Why scripts do not get this function, or `None` if they do.
    pub(crate) fn refusal(&self, offer: &Offer) -> Option<String> {
        let missing = self.missing(offer.needs)?;
        let name = offer.name.to_string_lossy();
        let how_to_allow = (self.how_to_allow)(&missing);
        Some(format!("'{name}' needs a permission. {how_to_allow}"))
    }
}

/// Pushes a function that only raises the refusal, for a script that calls it. So a module that has it still loads.
///
/// # Safety
/// `l` must be running a protected call, with room for two values.
pub(crate) unsafe fn push_refused(l: *mut lua_State, refusal: &str) {
    // SAFETY: as above. Luau copies the text.
    unsafe {
        lua_pushlstring(l, refusal.as_ptr().cast(), refusal.len());
        lua_pushcclosurek(l, Some(refuse), c"refused".as_ptr(), 1, None);
    }
}

/// # Safety
/// Only for Luau, as the function that `push_refused` makes.
unsafe extern "C-unwind" fn refuse(l: *mut lua_State) -> c_int {
    /// A script can call itself often before it calls this.
    const MOST_CALLERS: c_int = 10;

    abort_on_panic(|| {
        // SAFETY: the call is running, and has room for these few values. Its first upvalue is a text.
        unsafe {
            let mut message = text_at(l, FIRST_UPVALUE);
            // A module between this and the script, such as one of a library, says nothing about the script. So
            // the error names the callers too. `raise` names the first one.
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
