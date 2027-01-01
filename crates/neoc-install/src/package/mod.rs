//! `neoc package`: checks a package as `neoc install` will, builds its native module, and publishes a version that others can install.
//!
//! Only `build` runs code of the package. The others read its files, and never load a library.

mod arguments;
mod build;
mod check;
mod on_github;
mod publish;

use std::{
    ffi::OsString,
    io::{self, Write},
    process::ExitCode,
};

use neoc_packages::installer;

use crate::{Error, fail, names::ReservedAliases, tell, visible};
use arguments::{Action, Asked};

const USAGE: &str = "\
usage: neoc package check [--assets FOLDER] [PACKAGE]
       neoc package build [--assets FOLDER] [PACKAGE] [-- CARGO_ARGUMENT...]
       neoc package publish --output FOLDER [--assets FOLDER] [--github OWNER/REPOSITORY] [PACKAGE]
       neoc package -h | --help | -V | --version";

/// What `--help` shows behind [`USAGE`].
const HELP: &str = "\
PACKAGE is the folder with `loom.config.luau`. Without it, that is the current one.

commands:
  check    says whether the package can be published, and which files it has
  build    builds its native module for this system. This needs Rust, and runs code of the package
  publish  writes the version in `loom.config.luau` into a new folder, for `neoc install`

flags:
  --assets FOLDER            where the native modules are, for all systems. Without it, in `target/neoc-package` of PACKAGE
  --output FOLDER            where `publish` makes the folder NAME-VERSION. Not in PACKAGE
  --github OWNER/REPOSITORY  then also makes a release on GitHub of the tag `vVERSION`, which must be there. This needs `gh`
  -h, --help                 shows this
  -V, --version              shows the version";

/// Does what the arguments of the user ask for, and prints what came of it. The host has these aliases itself, separated by
/// commas, and this for native modules.
pub fn run(
    arguments: impl IntoIterator<Item = OsString>,
    reserved_aliases: &str,
    native_capabilities: &[&str],
) -> ExitCode {
    let action = match arguments::parse(arguments.into_iter()) {
        Ok(Asked::Do(action)) => action,
        Ok(Asked::Help) => {
            return tell(&format!(
                "Checks, builds and publishes a package.\n\n{USAGE}\n\n{HELP}"
            ));
        }
        Ok(Asked::Version) => return tell(concat!("neoc ", env!("CARGO_PKG_VERSION"))),
        Err(problem) => {
            let _ = writeln!(io::stderr(), "{}\n{USAGE}", visible(&problem));
            return ExitCode::FAILURE;
        }
    };
    let reserved = match ReservedAliases::parse(reserved_aliases) {
        Ok(reserved) => reserved,
        Err(error) => return fail(&format!("{}: {error}", installer::RESERVED_ALIASES)),
    };
    let host = Host {
        reserved,
        offered: native_capabilities,
    };
    match act(&action, &host) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // A package can have several mistakes, each in a line of its own.
            for line in error.lines() {
                let _ = writeln!(io::stderr(), "{}", visible(line));
            }
            ExitCode::FAILURE
        }
    }
}

/// What the program has that checks the package, which stands for those that will install it.
pub struct Host<'a> {
    reserved: ReservedAliases,
    offered: &'a [&'a str],
}

fn act(action: &Action, host: &Host) -> Result<(), Error> {
    match action {
        Action::Check { package, assets } => check::run(package, assets.as_deref(), host),
        Action::Build {
            package,
            assets,
            cargo,
        } => build::run(package, assets.as_deref(), cargo, host),
        Action::Publish {
            package,
            assets,
            output,
            github,
        } => publish::run(package, assets.as_deref(), output, github.as_ref(), host),
    }
}

/// One line on stdout. Goes on if nobody can read it.
fn say(line: &str) {
    let _ = writeln!(io::stdout(), "{}", visible(line));
}
