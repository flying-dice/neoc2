//! Texts of the system, such as paths and arguments, as the bytes that scripts have: on Unix any, elsewhere UTF-8.

use std::ffi::OsStr;

use crate::error::Error;

#[cfg(unix)]
pub fn from_bytes(bytes: &[u8]) -> Result<&OsStr, Error> {
    Ok(std::os::unix::ffi::OsStrExt::from_bytes(bytes))
}

#[cfg(not(unix))]
pub fn from_bytes(bytes: &[u8]) -> Result<&OsStr, Error> {
    let text = std::str::from_utf8(bytes);
    text.map(OsStr::new)
        .map_err(|_| Error::NotUtf8(String::from_utf8_lossy(bytes).as_ref().into()))
}
