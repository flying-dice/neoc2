use std::{
    env, fmt, io,
    path::{Path, PathBuf},
};

/// Why something about the running program is not known.
#[derive(Debug)]
pub enum Error {
    CurrentDirectory(io::Error),
    ExecutablePath(io::Error),
    NoHomeDirectory,
    NoArgument(u32),
    NotUtf8(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::CurrentDirectory(error) => {
                write!(f, "failed to get current working directory: {error}")
            }
            Self::ExecutablePath(error) => write!(f, "failed to get executable path: {error}"),
            Self::NoHomeDirectory => f.write_str("failed to get home directory"),
            Self::NoArgument(place) => write!(f, "there is no argument {place}"),
            Self::NotUtf8(path) => write!(f, "not UTF-8: {}", path.display()),
        }
    }
}

impl std::error::Error for Error {}

/// How many arguments the program got, without its own name.
pub fn argument_count() -> u32 {
    let count = env::args_os().skip(1).len();
    count.try_into().unwrap_or(u32::MAX)
}

/// The argument at this place, of which the first is 0.
pub fn argument(place: u32) -> Result<String, Error> {
    let index = usize::try_from(place).map_err(|_| Error::NoArgument(place))?;
    let argument = env::args_os().skip(1).nth(index);
    text(argument.ok_or(Error::NoArgument(place))?.as_ref())
}

pub fn current_directory() -> Result<String, Error> {
    text(&env::current_dir().map_err(Error::CurrentDirectory)?)
}

pub fn home_directory() -> Result<String, Error> {
    text(&env::home_dir().ok_or(Error::NoHomeDirectory)?)
}

pub fn executable_path() -> Result<String, Error> {
    text(&env::current_exe().map_err(Error::ExecutablePath)?)
}

fn text(path: &Path) -> Result<String, Error> {
    let text = path.to_str().ok_or_else(|| Error::NotUtf8(path.into()))?;
    Ok(text.to_owned())
}
