//! `neoc install`: puts the packages into a project that its `loom.config.luau` names.
//!
//! A package is a repository on GitHub, and a version of it a tag, such as `v1.2.0`. It can also come from a folder, an archive or
//! any Git repository. What is installed stands in
//! `neoc.lock`, with checksums. Scripts find a package by an alias in the project's
//! `.luaurc`, or in its `.config.luau` if it has that, so that Luau's `require`, its checker
//! and editors need to know nothing about packages.
//!
//! `neoc` starts this program, and does not have it built in: every script would start later, by the time that it takes to
//! load the code for downloads. Other hosts start it in the same way, and [say which aliases they have](installer).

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
mod luau_data;
mod manifest;
mod names;
mod package_aliases;
mod project;
mod release;
mod requested_modules;
mod rust_types;
mod select;
mod shown;
mod source;
mod system;
mod user_files;
mod web;

use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    iter::Peekable,
    process::ExitCode,
};

use neoc_packages::installer;

use install::{Request, install};
use names::ReservedAliases;

/// What went wrong, for the person who ran the command.
type Error = String;

const USAGE: &str = "usage: neoc install [--locked | OWNER/REPOSITORY[@VERSION] | PATH | URL | GIT_REPOSITORY[#TAG]]";

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1).peekable();
    let (Some(reserved), Some(request)) = (
        parse_reserved_aliases(&mut arguments),
        parse_request(arguments),
    ) else {
        return fail(USAGE);
    };
    let reserved = match ReservedAliases::parse(&reserved) {
        Ok(reserved) => reserved,
        Err(error) => return fail(&format!("{}: {error}", installer::RESERVED_ALIASES)),
    };
    match install(&request, &reserved) {
        Ok(report) => {
            // The packages are installed, also if nobody reads this.
            let lines: Vec<_> = report.lines.iter().map(|line| visible(line)).collect();
            let _ = writeln!(io::stdout(), "{}", lines.join("\n"));
            if let Some(warning) = report.warning_for_types {
                let _ = writeln!(io::stderr(), "{}", visible(&warning));
            }
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error),
    }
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

/// Those of `neoc`, unless a host says others with the first argument.
fn parse_reserved_aliases(
    arguments: &mut Peekable<impl Iterator<Item = OsString>>,
) -> Option<String> {
    if arguments
        .next_if(|first| first == installer::RESERVED_ALIASES)
        .is_none()
    {
        return Some(installer::NEOC_ALIASES.to_owned());
    }
    arguments.next()?.into_string().ok()
}

fn parse_request(mut arguments: impl Iterator<Item = OsString>) -> Option<Request> {
    let request = match arguments.next() {
        None => Request::All,
        Some(argument) if argument == "--locked" => Request::Locked,
        Some(argument) => {
            let package = argument.into_string().ok()?;
            if package.starts_with('-') {
                return None;
            }
            Request::Package(package)
        }
    };
    arguments.next().is_none().then_some(request)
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
