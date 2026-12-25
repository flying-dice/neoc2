use std::env;

use crate::error::{Error, utf8_path};

/// The folder that the program runs in. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn current_directory() -> Result<String, Error> {
    utf8_path(&env::current_dir().map_err(Error::CurrentDirectory)?)
}

/// The home folder of the user. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn home_directory() -> Result<String, Error> {
    utf8_path(&env::home_dir().ok_or(Error::NoHomeDirectory)?)
}

/// The file of the running program. [`Error::NotUtf8`] if its path is not UTF-8.
pub fn executable_path() -> Result<String, Error> {
    utf8_path(&env::current_exe().map_err(Error::ExecutablePath)?)
}
