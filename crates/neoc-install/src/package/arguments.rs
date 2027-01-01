//! What stands behind `neoc package` on the command line.

use std::{ffi::OsString, path::PathBuf};

use crate::release::Repository;

#[derive(Debug, PartialEq)]
pub enum Asked {
    Help,
    Version,
    Do(Action),
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Check {
        package: PathBuf,
        assets: Option<PathBuf>,
    },
    Build {
        package: PathBuf,
        assets: Option<PathBuf>,
        /// For cargo, as they were written.
        cargo: Vec<OsString>,
    },
    Publish {
        package: PathBuf,
        assets: Option<PathBuf>,
        output: PathBuf,
        github: Option<Repository>,
    },
}

/// The errors leave out the values of unknown options, which can be passwords. Logs keep what is on stderr.
pub fn parse(arguments: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let mut arguments = arguments.peekable();
    let command = arguments.next().ok_or("no command is named")?;
    let command = command.to_str().unwrap_or_default();
    match command {
        "-h" | "--help" => return Ok(Asked::Help),
        "-V" | "--version" => return Ok(Asked::Version),
        "check" | "build" | "publish" => {}
        _ if command.starts_with('-') => return Err(no_option(command)),
        _ => return Err(format!("there is no command `{command}`")),
    }
    let (mut package, mut assets, mut output, mut github) = (None, None, None, None);
    let mut cargo = Vec::new();
    while let Some(argument) = arguments.next() {
        // What is not UTF-8 can only be a folder.
        let text = argument.to_str().unwrap_or_default();
        if !text.starts_with('-') {
            if package.replace(PathBuf::from(argument)).is_some() {
                return Err("only one package can be named".to_owned());
            }
            continue;
        }
        let (name, value) = match text.split_once('=') {
            Some((name, value)) => (name, Some(OsString::from(value))),
            None => (text, None),
        };
        let place = match (command, name) {
            (_, "-h" | "--help") if value.is_none() => return Ok(Asked::Help),
            (_, "-V" | "--version") if value.is_none() => return Ok(Asked::Version),
            ("build", "--") if value.is_none() => {
                cargo = arguments.collect();
                break;
            }
            (_, "--assets") => &mut assets,
            ("publish", "--output") => &mut output,
            ("publish", "--github") => &mut github,
            _ => return Err(no_option(text)),
        };
        let is_value = |next: &OsString| !next.as_encoded_bytes().starts_with(b"-");
        let value = value.or_else(|| arguments.next_if(is_value));
        let value = value.filter(|value| !value.is_empty());
        let value = value.ok_or_else(|| format!("{name} needs a value"))?;
        if place.replace(value).is_some() {
            return Err(format!("{name} is there twice"));
        }
    }
    let package = package.unwrap_or_else(|| ".".into());
    let assets = assets.map(PathBuf::from);
    Ok(Asked::Do(match command {
        "check" => Action::Check { package, assets },
        "build" => Action::Build {
            package,
            assets,
            cargo,
        },
        _ => Action::Publish {
            package,
            assets,
            output: output.ok_or("publish needs --output FOLDER")?.into(),
            github: github
                .map(|repository| repository.to_string_lossy().parse::<Repository>())
                .transpose()?,
        },
    }))
}

fn no_option(option: &str) -> String {
    match option.split_once('=') {
        Some((name, _)) => format!("there is no option `{name}=…`"),
        None => format!("there is no option `{option}`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Asked, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn each_command_has_its_options() {
        let expected = Action::Check {
            package: ".".into(),
            assets: None,
        };
        assert_eq!(parsed("check"), Ok(Asked::Do(expected)));
        let expected = Action::Build {
            package: "pears".into(),
            assets: Some("built".into()),
            cargo: vec!["--features".into(), "x".into()],
        };
        let line = "build pears --assets built -- --features x";
        assert_eq!(parsed(line), Ok(Asked::Do(expected)));
        let expected = Action::Publish {
            package: "pears".into(),
            assets: None,
            output: "../out".into(),
            github: Some("example/pears".parse().unwrap()),
        };
        let line = "publish --output=../out --github Example/Pears pears";
        assert_eq!(parsed(line), Ok(Asked::Do(expected)));
        assert_eq!(parsed("publish --help"), Ok(Asked::Help));
        assert_eq!(parsed("-V"), Ok(Asked::Version));
    }

    #[test]
    fn a_wrong_command_line_says_what_is_wrong() {
        for (line, problem) in [
            ("", "no command is named"),
            ("upload", "there is no command `upload`"),
            ("--force", "there is no option `--force`"),
            ("check --output out", "there is no option `--output`"),
            ("check --token=secret", "there is no option `--token=…`"),
            ("check -- x", "there is no option `--`"),
            ("check a b", "only one package can be named"),
            ("check --assets", "--assets needs a value"),
            ("publish --output --github a/b", "--output needs a value"),
            ("publish --output= x", "--output needs a value"),
            ("publish --output a --output b", "--output is there twice"),
            ("publish", "publish needs --output FOLDER"),
            (
                "publish --output out --github pears",
                "`pears` is not a repository on GitHub, such as `example/pears`",
            ),
        ] {
            assert_eq!(parsed(line), Err(problem.to_owned()), "{line}");
        }
    }
}
