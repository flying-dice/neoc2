//! Texts of the system, such as paths and arguments, as the bytes that scripts have. As in Lute, these are any on Unix. Windows has UTF-16, which
//! is UTF-8 here, with one half of a surrogate pair as three bytes, because Windows allows that in names (WTF-8).

use std::{
    borrow::Cow,
    ffi::{OsStr, OsString},
};

/// `None` if the system cannot have such a text.
#[cfg(unix)]
pub fn from_bytes(bytes: &[u8]) -> Option<Cow<'_, OsStr>> {
    let text: &OsStr = std::os::unix::ffi::OsStrExt::from_bytes(bytes);
    Some(text.into())
}

/// `None` if the system cannot have such a text.
#[cfg(not(unix))]
pub fn from_bytes(bytes: &[u8]) -> Option<Cow<'_, OsStr>> {
    if let Ok(text) = str::from_utf8(bytes) {
        return Some(OsStr::new(text).into());
    }
    let mut units = Vec::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let (text, after) = match str::from_utf8(rest) {
            Ok(text) => (text, &[][..]),
            Err(error) => {
                let (text, after) = rest.split_at(error.valid_up_to());
                (str::from_utf8(text).ok()?, after)
            }
        };
        units.extend(text.encode_utf16());
        rest = match after {
            [] => after,
            &[
                0xED,
                second @ 0xA0..=0xBF,
                third @ 0x80..=0xBF,
                ref after @ ..,
            ] => {
                units.push(0xD000 | u16::from(second & 0x3F) << 6 | u16::from(third & 0x3F));
                after
            }
            _ => return None,
        };
    }
    let text: OsString = std::os::windows::ffi::OsStringExt::from_wide(&units);
    Some(text.into())
}

pub fn into_bytes(text: OsString) -> Vec<u8> {
    // These are the bytes that the comment above describes.
    text.into_encoded_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_of_the_system_comes_back_as_it_was() {
        let half_a_pair = b"pears \xED\xA0\xBD plums \xF0\x9F\x8D\x90";
        for text in [&b""[..], "Plätze".as_bytes(), half_a_pair] {
            let back = into_bytes(from_bytes(text).unwrap().into_owned());
            assert_eq!(back, text);
        }
        assert_eq!(from_bytes(b"pears \xFF").is_some(), cfg!(unix));
        assert_eq!(from_bytes(b"\xED\xA0").is_some(), cfg!(unix));
    }
}
