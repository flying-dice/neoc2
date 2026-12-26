//! Texts of the system, such as paths and arguments, as the bytes that scripts have: on Unix any, elsewhere UTF-8.

use std::ffi::{OsStr, OsString};

use crate::error::Error;
#[cfg(not(unix))]
use crate::error::shown;

#[cfg(unix)]
pub fn from_bytes(bytes: &[u8]) -> Result<&OsStr, Error> {
    Ok(std::os::unix::ffi::OsStrExt::from_bytes(bytes))
}

#[cfg(not(unix))]
pub fn from_bytes(bytes: &[u8]) -> Result<&OsStr, Error> {
    let text = std::str::from_utf8(bytes);
    text.map(OsStr::new)
        .map_err(|_| Error::NotUtf8(shown(bytes).into()))
}

#[cfg(unix)]
pub fn into_bytes(text: OsString) -> Result<Vec<u8>, Error> {
    Ok(std::os::unix::ffi::OsStringExt::into_vec(text))
}

#[cfg(not(unix))]
pub fn into_bytes(text: OsString) -> Result<Vec<u8>, Error> {
    let text = text.into_string();
    text.map(String::into_bytes)
        .map_err(|text| Error::NotUtf8(text.into()))
}
