//! What stands behind `neoc` on the command line.

use std::{env, ffi::OsString, sync::OnceLock};

pub struct Arguments {
    /// Whether scripts run as native code, if Luau can make it here.
    pub wants_native_code: bool,
    /// The file of the script, and what is behind it. Empty if there is no file.
    pub of_script: Vec<OsString>,
}

impl Arguments {
    /// Kept, because each call to `args_os` copies all of them.
    pub fn get() -> &'static Self {
        static ARGUMENTS: OnceLock<Arguments> = OnceLock::new();
        ARGUMENTS.get_or_init(|| {
            let mut arguments = env::args_os().skip(1).peekable();
            Self {
                wants_native_code: arguments.next_if(|first| first == "--no-native").is_none(),
                of_script: arguments.collect(),
            }
        })
    }
}
