//! `neoc install`: puts the packages into a project that its `loom.config.luau` names.
//!
//! A package is a repository on GitHub, and a version of it a tag, such as `v1.2.0`. It can also come from a folder, an archive or
//! any Git repository. What is installed stands in
//! `neoc.lock`, with checksums. Scripts find a package by an alias in the project's
//! `.luaurc`, or in its `.config.luau` if it has that, so that Luau's `require`, its checker
//! and editors need to know nothing about packages.
//!
//! `neoc` has this library built in, so it needs no other program for it. Other hosts start the program `neoc-install`, and
//! [say what they have](installer).
//!
//! `neoc package` is here too, because it checks a package by what an installation does with it.

mod add;
mod aliases;
mod archive;
mod changes;
mod checksum;
mod disk;
mod downloads;
mod git;
mod github;
mod install;
mod layout;
mod lock;
mod manifest;
mod names;
mod package;
mod package_aliases;
mod project;
mod release;
mod requested_modules;
mod select;
mod shown;
mod source;
mod system;
mod user_files;
mod web;

use std::{
    ffi::OsString,
    io::{self, Write},
    process::ExitCode,
};

use neoc_packages::installer;

use install::{Request, install};
use names::ReservedAliases;

pub use package::run as run_package;

/// What went wrong, for the person who ran the command.
type Error = String;

const USAGE: &str = "\
usage: neoc install [--locked | OWNER/REPOSITORY[@VERSION] | PATH | URL | GIT_REPOSITORY[#TAG]]
       neoc install -h | --help | -V | --version";

/// What `--help` shows behind [`USAGE`].
const HELP: &str = "\
Without an argument, installs what `loom.config.luau` names. With a package, adds it or changes its version.

flags:
  --locked       fails if `neoc.lock` does not fit `loom.config.luau`, instead of changing it
  -h, --help     shows this
  -V, --version  shows the version

environment:
  NEOC_GITHUB_URL  where packages of GitHub come from instead, such as a mirror";

/// What the arguments of the user ask for.
enum Asked {
    Help,
    Version,
    Install(Request),
}

/// Does what the arguments of the user ask for, in the current directory, and prints what came of it. The host has these aliases
/// itself, separated by commas, and this for native modules.
///
/// All arguments are the user's: none of them can change what the host says that it has.
pub fn run(
    arguments: impl IntoIterator<Item = OsString>,
    reserved_aliases: &str,
    native_capabilities: &[&str],
) -> ExitCode {
    let request = match parse_request(arguments.into_iter()) {
        Ok(Asked::Install(request)) => request,
        Ok(Asked::Help) => {
            return tell(&format!(
                "Installs packages into a project.\n\n{USAGE}\n\n{HELP}"
            ));
        }
        Ok(Asked::Version) => return tell(concat!("neoc ", env!("CARGO_PKG_VERSION"))),
        Err(problem) => return wrong_usage(&problem),
    };
    let reserved = match ReservedAliases::parse(reserved_aliases) {
        Ok(reserved) => reserved,
        Err(error) => return fail(&format!("{}: {error}", installer::RESERVED_ALIASES)),
    };
    match install(&request, &reserved, native_capabilities) {
        Ok(lines) => {
            // The packages are installed, also if nobody reads this.
            let lines: Vec<_> = lines.iter().map(|line| visible(line)).collect();
            let _ = writeln!(io::stdout(), "{}", lines.join("\n"));
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error),
    }
}

/// Goes on if nobody can read it.
fn tell(text: &str) -> ExitCode {
    let _ = writeln!(io::stdout(), "{text}");
    ExitCode::SUCCESS
}

/// Says what is wrong with the command line, and how it is used.
pub fn wrong_usage(problem: &str) -> ExitCode {
    let _ = writeln!(io::stderr(), "{}\n{USAGE}", visible(problem));
    ExitCode::FAILURE
}

/// Not with `eprintln`, which panics if nobody can read this.
fn fail(reason: &str) -> ExitCode {
    let _ = writeln!(io::stderr(), "{}", visible(reason));
    ExitCode::FAILURE
}

/// The line with all that a terminal would not show as it is, such as `\u{1b}`. Much of what neoc says has texts from
/// packages in it, which could clear the screen, or begin a new line that looks like one of neoc.
fn visible(line: &str) -> String {
    let mut visible = String::with_capacity(line.len());
    for letter in line.chars() {
        match letter {
            '\'' | '"' | '\\' => visible.push(letter),
            _ => visible.extend(letter.escape_debug()),
        }
    }
    visible
}

/// The errors leave out what an address could have in it, such as a password. Logs keep what is on stderr.
fn parse_request(mut arguments: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let request = match arguments.next() {
        None => Request::All,
        Some(argument) if argument == "-h" || argument == "--help" => return Ok(Asked::Help),
        Some(argument) if argument == "-V" || argument == "--version" => return Ok(Asked::Version),
        Some(argument) if argument == "--locked" => Request::Locked,
        Some(argument) => {
            let package = argument.into_string();
            let package = package.map_err(|_| "the name of the package is not a text in UTF-8")?;
            if package.starts_with('-') {
                return Err(match package.split_once('=') {
                    Some((name, _)) => format!("there is no option `{name}=…`"),
                    None => format!("there is no option `{package}`"),
                });
            }
            Request::Package(package)
        }
    };
    if arguments.next().is_none() {
        return Ok(Asked::Install(request));
    }
    Err(match request {
        Request::Locked => "--locked takes no package".to_owned(),
        _ => "only one package can be named".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_from_a_package_cannot_pretend_to_be_neoc() {
        assert_eq!(
            visible("`@x\u{1b}[2J\ninstalled\u{202e}` in \"C:\\é\""),
            r#"`@x\u{1b}[2J\ninstalled\u{202e}` in "C:\é""#
        );
    }
}
