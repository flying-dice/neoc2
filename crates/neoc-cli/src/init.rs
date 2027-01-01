//! `neoc init`: writes a first script into a folder.

use std::{
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
};

use neoc_packages::new_files;

use crate::arguments::{About, is_flag, no_option};

const USAGE: &str = "\
usage: neoc init [FOLDER]
       neoc init -h | --help | -V | --version";

/// What `--help` shows behind [`USAGE`].
const HELP: &str = "\
Without FOLDER, writes into the current one. Makes FOLDER if it is not there. If there is a `main.luau` already, changes nothing and fails.

flags:
  -h, --help     shows this
  -V, --version  shows the version";

const MAIN: &str = "main.luau";
/// Needs no package.
const SCRIPT: &str = "print(\"Hello from neoc\")\n";

#[derive(Debug, PartialEq)]
enum Asked {
    About(About),
    Init(PathBuf),
}

/// Does what the arguments behind `init` ask for, and says what came of it.
pub fn run(arguments: impl Iterator<Item = OsString>) -> Result<(), String> {
    let text = match parse(arguments).map_err(|problem| format!("{problem}\n{USAGE}"))? {
        Asked::About(About::Help) => {
            format!("Writes a first script into a folder.\n\n{USAGE}\n\n{HELP}")
        }
        Asked::About(About::Version) => concat!("neoc ", env!("CARGO_PKG_VERSION")).to_owned(),
        Asked::Init(folder) => {
            new_files::make_folder(&folder)?;
            new_files::write(&folder, &[(MAIN, SCRIPT)])?;
            let script = new_files::as_argument(&folder.join(MAIN));
            format!("created {MAIN}\nRun it with: neoc {script}")
        }
    };
    // Goes on if nobody can read it.
    let _ = writeln!(io::stdout(), "{text}");
    Ok(())
}

fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let mut folder = None;
    for argument in arguments {
        if argument == "-h" || argument == "--help" {
            return Ok(Asked::About(About::Help));
        }
        if argument == "-V" || argument == "--version" {
            return Ok(Asked::About(About::Version));
        }
        if is_flag(&argument) {
            return Err(no_option(&argument.to_string_lossy()));
        }
        // As from a variable that is not set. It would mean the current folder.
        if argument.is_empty() {
            return Err("FOLDER is empty".to_owned());
        }
        if folder.replace(PathBuf::from(argument)).is_some() {
            return Err("`init` takes only one FOLDER".to_owned());
        }
    }
    Ok(Asked::Init(folder.unwrap_or_else(|| ".".into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_the_only_argument() {
        for (arguments, expected) in [
            (&[][..], Ok(Asked::Init(".".into()))),
            (&["my shop"], Ok(Asked::Init("my shop".into()))),
            (&["shop", "--help"], Ok(Asked::About(About::Help))),
            (&["-V"], Ok(Asked::About(About::Version))),
            (&[""], Err("FOLDER is empty")),
            (&["a", "b"], Err("`init` takes only one FOLDER")),
            (&["--force"], Err("there is no option `--force`")),
            (&["--token=secret"], Err("there is no option `--token=…`")),
        ] {
            let parsed = parse(arguments.iter().map(OsString::from));
            assert_eq!(parsed, expected.map_err(str::to_owned), "{arguments:?}");
        }
    }
}
