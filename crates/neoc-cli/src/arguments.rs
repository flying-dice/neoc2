//! What stands behind `neoc` on the command line.

use std::{
    env,
    ffi::{OsStr, OsString},
    iter::Peekable,
};

/// What `neoc` says about itself, instead of doing anything.
#[derive(Debug, PartialEq)]
pub enum About {
    Help,
    Version,
}

#[derive(Debug, PartialEq)]
pub struct Arguments {
    /// Set by `--help` and `--version`. What is behind them is not read.
    pub about: Option<About>,
    /// Whether scripts run as native code, if Luau can make it here.
    pub wants_native_code: bool,
    /// The modules that scripts may load.
    pub allowed: Vec<String>,
    /// Whether they may load every module, whatever `allowed` lists. This is `-A`.
    pub allows_everything: bool,
    /// Whether to ask at the terminal about a module that is not allowed.
    pub can_ask: bool,
    /// Whether to run nothing, and to take back the answers `always` for the file. This is `--forget`.
    pub forgets: bool,
    /// The file of the script, and what is behind it. Empty if there is no file.
    pub of_script: Vec<OsString>,
}

impl Arguments {
    /// Those of this program. The error says what is wrong with them.
    pub fn get() -> Result<Self, String> {
        Self::parse(env::args_os().skip(1))
    }

    /// Those behind a command that runs scripts, such as `neoc eval`. It takes the same flags, but for `--forget`.
    pub fn of_command(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        Self::parse(arguments)?.without_forget()
    }

    pub fn of_eval(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        Self::parse_flags(arguments, true)?.without_forget()
    }

    fn without_forget(self) -> Result<Self, String> {
        if self.forgets && self.about.is_none() {
            return Err("there is no option `--forget` for this command".into());
        }
        Ok(self)
    }

    /// For a program that `neoc build` has made. All of its arguments are for the script, after the name of the program in the place of the file. So nobody
    /// can allow anything with them, and there is no question.
    pub fn of_built_program() -> Self {
        Self {
            can_ask: false,
            of_script: env::args_os().collect(),
            ..Self::without_any()
        }
    }

    fn without_any() -> Self {
        Self {
            about: None,
            wants_native_code: true,
            allowed: Vec::new(),
            allows_everything: false,
            can_ask: true,
            forgets: false,
            of_script: Vec::new(),
        }
    }

    /// Flags come first, and `--allow` takes the argument behind it. The first other one that is no flag is the script, and all
    /// behind it is for the script.
    fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Self, String> {
        Self::parse_flags(arguments, false)
    }

    fn parse_flags(
        arguments: impl Iterator<Item = OsString>,
        allow_separator: bool,
    ) -> Result<Self, String> {
        let mut result = Self::without_any();
        let mut arguments = arguments.peekable();
        while let Some(flag) = next_flag(&mut arguments) {
            match flag.as_str() {
                "--" if allow_separator => break,
                "-h" | "--help" => return Ok(result.with_about(About::Help)),
                "-V" | "--version" => return Ok(result.with_about(About::Version)),
                "--no-native" => result.wants_native_code = false,
                "-A" | "--allow-all" => result.allows_everything = true,
                "--no-prompt" => result.can_ask = false,
                "--forget" => result.forgets = true,
                "--allow" => {
                    let names = arguments.next_if(|next| !is_flag(next));
                    result.allow(&names.unwrap_or_default().to_string_lossy())?;
                }
                other => match other.split_once('=') {
                    Some(("--allow", names)) => result.allow(names)?,
                    _ => return Err(no_option(other)),
                },
            }
        }
        result.of_script = arguments.collect();
        Ok(result)
    }

    fn with_about(mut self, about: About) -> Self {
        self.about = Some(about);
        self
    }

    fn allow(&mut self, names: &str) -> Result<(), String> {
        let mut names = names_in(names).peekable();
        if names.peek().is_none() {
            return Err("--allow: no module is named".into());
        }
        self.allowed.extend(names);
        Ok(())
    }
}

/// The names between the commas. Spaces around them and empty ones do not matter.
pub fn names_in(text: &str) -> impl Iterator<Item = String> {
    let names = text.split(',').map(str::trim);
    names.filter(|name| !name.is_empty()).map(str::to_owned)
}

pub fn is_flag(argument: &OsStr) -> bool {
    argument.as_encoded_bytes().starts_with(b"-")
}

/// Shows `…` for what is behind a `=`. It can be a password, and logs keep what is on stderr.
pub fn no_option(flag: &str) -> String {
    match flag.split_once('=') {
        Some((name, _)) => format!("there is no option `{name}=…`"),
        None => format!("there is no option `{flag}`"),
    }
}

/// How to allow this module, for people to copy.
pub fn flag_to_allow(module: &str) -> String {
    // Behind a space, a name like a flag would be one.
    let separator = if is_flag(OsStr::new(module)) {
        '='
    } else {
        ' '
    };
    format!("--allow{separator}{module}")
}

/// A file whose name starts with `-` can still be run, as `./-name.luau`.
fn next_flag(arguments: &mut Peekable<impl Iterator<Item = OsString>>) -> Option<String> {
    let flag = arguments.next_if(|next| is_flag(next))?;
    Some(OsStr::to_string_lossy(&flag).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: &str) -> Result<Arguments, String> {
        Arguments::parse(arguments.split_whitespace().map(OsString::from))
    }

    #[test]
    fn flags_in_front_of_the_script_are_for_neoc() {
        let flags = "--allow @neoc/stdio,pears --no-native --allow=plums, --no-prompt";
        let arguments = parse(&format!("{flags} main.luau -A"));
        let expected = Arguments {
            about: None,
            wants_native_code: false,
            allowed: vec!["@neoc/stdio".into(), "pears".into(), "plums".into()],
            allows_everything: false,
            can_ask: false,
            forgets: false,
            of_script: vec!["main.luau".into(), "-A".into()],
        };
        assert_eq!(arguments, Ok(expected));
    }

    #[test]
    fn help_and_version_count_only_before_the_script() {
        for (line, about) in [
            ("-h", Some(About::Help)),
            ("--help", Some(About::Help)),
            ("-V", Some(About::Version)),
            ("-A --version main.luau --help", Some(About::Version)),
            ("main.luau -h --help -V --version", None),
        ] {
            assert_eq!(parse(line).map(|parsed| parsed.about), Ok(about), "{line}");
        }
    }

    #[test]
    fn eval_accepts_a_separator_before_a_leading_comment() {
        let args = ["--no-native", "--", "--!strict\nprint(42)", "--"];
        let parsed = Arguments::of_eval(args.into_iter().map(OsString::from)).unwrap();
        assert_eq!(parsed.of_script, args[2..]);
        assert!(!parsed.wants_native_code);
        assert!(Arguments::of_eval([OsString::from("--typo")].into_iter()).is_err());
    }

    #[test]
    fn a_command_takes_the_flags_of_a_script_but_not_forget() {
        let of_command =
            |line: &str| Arguments::of_command(line.split_whitespace().map(OsString::from));
        let line = "--allow pears --no-prompt main.luau --forget";
        assert_eq!(of_command(line), parse(line));
        assert!(of_command("--forget main.luau").is_err());
        let about = of_command("--forget --help").map(|parsed| parsed.about);
        assert_eq!(about, Ok(Some(About::Help)));
    }

    #[test]
    fn a_flag_that_is_not_right_is_an_error() {
        for flag in [
            "--allow=",
            "--allow ,",
            "--allow --no-prompt",
            "--alow=pears",
            "--",
            "-a",
            "-",
        ] {
            assert!(parse(&format!("{flag} main.luau")).is_err(), "{flag}");
        }
        assert!(parse("--allow").is_err());
    }
}
