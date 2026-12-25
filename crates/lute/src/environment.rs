//! The environment variables that scripts see, and that the programs they start get.
//!
//! What a script changes is kept here, and does not change the environment of this process. Rust calls that unsafe,
//! because another thread can read it meanwhile.

use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    sync::{Mutex, MutexGuard, PoisonError},
};

use crate::{error::Error, os_text};

/// The new value of each changed variable, or `None` if it was removed.
type Changes = BTreeMap<OsString, Option<OsString>>;

static CHANGES: Mutex<Changes> = Mutex::new(Changes::new());

/// Nothing if there is no such variable.
pub fn get(name: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    let value = value(os_text::from_bytes(name)?);
    Ok(value.map(OsString::into_encoded_bytes))
}

/// Sets a variable, or removes it if there is no value.
pub fn set(name: &[u8], value: Option<&[u8]>) -> Result<(), Error> {
    let shown = || String::from_utf8_lossy(name).into_owned();
    if name.is_empty() || name.contains(&b'=') || name.contains(&0) {
        return Err(Error::VariableName(shown()));
    }
    if value.is_some_and(|value| value.contains(&0)) {
        return Err(Error::VariableValue(shown()));
    }
    let name = key(os_text::from_bytes(name)?);
    let value = value.map(os_text::from_bytes).transpose()?;
    changes().insert(name, value.map(OsStr::to_owned));
    Ok(())
}

/// Every variable: each name, and behind it the value.
pub fn all() -> Vec<Vec<u8>> {
    let changes = changes();
    let unchanged = env::vars_os().filter(|(name, _)| !changes.contains_key(&key(name)));
    let changed = changes
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), value.clone()?)));
    unchanged
        .chain(changed)
        .flat_map(|(name, value)| [name, value].map(OsString::into_encoded_bytes))
        .collect()
}

pub(crate) fn value(name: &OsStr) -> Option<OsString> {
    match changes().get(&key(name)) {
        Some(changed) => changed.clone(),
        None => env::var_os(name),
    }
}

pub(crate) fn changes() -> MutexGuard<'static, Changes> {
    // A panic cannot leave it half changed.
    CHANGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Windows does not tell `Path` from `PATH`.
fn key(name: &OsStr) -> OsString {
    if cfg!(windows) {
        name.to_ascii_uppercase()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::*;

    #[test]
    fn a_change_is_seen_and_a_wrong_name_or_value_refused() {
        set(b"LUTE_PEARS", Some(b"3")).unwrap();
        assert_eq!(get(b"LUTE_PEARS").unwrap().unwrap(), b"3");
        assert!(
            all()
                .as_chunks()
                .0
                .contains(&[b"LUTE_PEARS".to_vec(), b"3".to_vec()])
        );
        set(b"LUTE_PEARS", None).unwrap();
        assert_eq!(get(b"LUTE_PEARS").unwrap(), None);
        for (name, value) in [("", "3"), ("A=B", "3"), ("A\0B", "3"), ("A", "3\0")] {
            let refused = set(name.as_bytes(), Some(value.as_bytes())).unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::InvalidInput, "{name:?}");
        }
    }
}
