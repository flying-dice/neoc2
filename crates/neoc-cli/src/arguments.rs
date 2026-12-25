//! What stands behind `neoc` on the command line.

use std::{
    env,
    ffi::{OsStr, OsString},
    iter::Peekable,
    sync::OnceLock,
};

use luau_vm::Permission;

#[derive(Debug, PartialEq)]
pub struct Arguments {
    /// Whether scripts run as native code, if Luau can make it here.
    pub wants_native_code: bool,
    /// What the scripts may reach.
    pub allowed: Vec<Permission>,
    /// The file of the script, and what is behind it. Empty if there is no file.
    pub of_script: Vec<OsString>,
}

impl Arguments {
    /// Kept, because each call to `args_os` copies all of them. The error says what is wrong with them.
    pub fn get() -> Result<&'static Self, &'static str> {
        static ARGUMENTS: OnceLock<Result<Arguments, String>> = OnceLock::new();
        let arguments = ARGUMENTS.get_or_init(|| Self::parse(env::args_os().skip(1)));
        arguments.as_ref().map_err(String::as_str)
    }

    /// What [`Self::of_script`] is for the running program. Empty if its arguments are wrong, but then no script runs
    /// that could ask.
    pub fn of_running_script() -> &'static [OsString] {
        Self::get().map_or(&[], |arguments| &arguments.of_script)
    }

    /// Flags come first. The first argument that is none is the script, and all behind it is for the script.
    fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut arguments = arguments.peekable();
        let mut wants_native_code = true;
        let mut allowed = Vec::new();
        while let Some(flag) = next_flag(&mut arguments) {
            if flag == "--no-native" {
                wants_native_code = false;
            } else if let Some(names) = flag.strip_prefix("--allow=") {
                for name in names.split(',') {
                    allowed.push(name.parse()?);
                }
            } else {
                return Err(format!("there is no option `{flag}`"));
            }
        }
        Ok(Self {
            wants_native_code,
            allowed,
            of_script: arguments.collect(),
        })
    }
}

/// A file whose name starts with `--` can still be run, as `./--name.luau`.
fn next_flag(arguments: &mut Peekable<impl Iterator<Item = OsString>>) -> Option<String> {
    let is_flag = |argument: &OsString| argument.as_encoded_bytes().starts_with(b"--");
    let flag = arguments.next_if(is_flag)?;
    Some(OsStr::to_string_lossy(&flag).into_owned())
}

#[cfg(test)]
mod tests {
    use luau_vm::Permission::{Network, Read, Write};

    use super::*;

    fn parse(arguments: &str) -> Result<Arguments, String> {
        Arguments::parse(arguments.split_whitespace().map(OsString::from))
    }

    #[test]
    fn flags_in_front_of_the_script_are_for_neoc() {
        let arguments =
            parse("--allow=read,write --no-native --allow=network main.luau --allow=all");
        let expected = Arguments {
            wants_native_code: false,
            allowed: vec![Read, Write, Network],
            of_script: vec!["main.luau".into(), "--allow=all".into()],
        };
        assert_eq!(arguments, Ok(expected));
    }

    #[test]
    fn a_flag_that_is_not_right_is_an_error() {
        for flag in ["--allow", "--allow=", "--allow=read,", "--alow=read", "--"] {
            assert!(parse(&format!("{flag} main.luau")).is_err(), "{flag}");
        }
    }
}
