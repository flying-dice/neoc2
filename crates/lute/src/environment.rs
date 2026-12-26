//! The environment variables that scripts see, and give to the programs they start.
//!
//! They are one for the whole program, as in Lute, so every VM in it sees what another one has changed. What a script
//! changes is kept here, and does not change the environment of this process: Rust calls that unsafe, because another thread
//! can read it meanwhile.

use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    path::Path,
    sync::{Mutex, PoisonError},
};

use name::Name;

use crate::{
    error::{Error, shown, utf8_path},
    os_text,
};

mod name;

/// What scripts have changed.
struct Changes {
    /// The value of each, or `None` if it was removed.
    variables: BTreeMap<Name, Option<OsString>>,
    /// Of all of them together.
    size: usize,
}

/// For all changes together. No system gives a program as much in its variables.
const MAX_SIZE_OF_CHANGES: usize = 64 << 20;

/// More than what the map and the system need for a change besides its texts.
const OVERHEAD_OF_CHANGE: usize = 256;

/// How much memory a change takes, so that many short ones count too.
fn size_of_change(name: &OsStr, value: Option<&OsStr>) -> usize {
    name.len() + value.map_or(0, OsStr::len) + OVERHEAD_OF_CHANGE
}

static CHANGES: Mutex<Changes> = Mutex::new(Changes::NONE);

/// A panic leaves them complete, because nothing in here panics between two steps of a change.
fn with_changes<T>(work: impl FnOnce(&mut Changes) -> T) -> T {
    work(&mut CHANGES.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Nothing if there is no such variable, or none can have this name.
pub fn get(name: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    with_changes(|changes| changes.get(name))
}

/// Sets a variable, or removes it if there is no value.
pub fn set(name: &[u8], value: Option<&[u8]>) -> Result<(), Error> {
    with_changes(|changes| changes.set(name, value))
}

/// Every variable: each name, and behind it the value. Without those that Windows hides, such as `=C:`, because
/// [`get`] and [`set`] do not take their names, and neither does a new program.
pub fn all() -> Result<Vec<Vec<u8>>, Error> {
    with_changes(|changes| changes.all())
}

/// The shell that the variables name, if they do: `COMSPEC` does on Windows, and elsewhere `SHELL`.
pub fn shell() -> Result<Option<Vec<u8>>, Error> {
    get(if cfg!(windows) { b"COMSPEC" } else { b"SHELL" })
}

/// The path in the first of these variables that is there, also if a script has set it. [`Error::NotUtf8`] if it is not UTF-8.
pub(crate) fn path_in(names: &[&str]) -> Result<Option<String>, Error> {
    for name in names {
        if let Some(path) = get(name.as_bytes())? {
            return utf8_path(Path::new(os_text::from_bytes(&path)?)).map(Some);
        }
    }
    Ok(None)
}

impl Changes {
    const NONE: Self = Self {
        variables: BTreeMap::new(),
        size: 0,
    };

    fn get(&self, name: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        // The system would take a name with a `=` for the start of another variable.
        let Ok(name) = checked_name(name) else {
            return Ok(None);
        };
        let changed = self.variables.get(&Name(name.to_owned())).cloned();
        let value = changed.unwrap_or_else(|| env::var_os(name));
        value.map(os_text::into_bytes).transpose()
    }

    /// Remembers it only if it then differs from the one of the process.
    fn set(&mut self, name: &[u8], value: Option<&[u8]>) -> Result<(), Error> {
        let name = checked_name(name)?.to_owned();
        if value.is_some_and(|value| value.len() > MAX_SIZE_OF_CHANGES) {
            return Err(Error::VariablesTooLarge);
        }
        let value = value.map(|value| checked_value(&name, value)).transpose()?;
        let is_unchanged = value == env::var_os(&name).as_deref();
        let size_of_new = size_of_change(&name, value);
        let name = Name(name);
        let old = self.variables.get_key_value(&name);
        let size_of_old = old.map_or(0, |(name, value)| size_of_change(&name.0, value.as_deref()));
        if is_unchanged {
            self.variables.remove(&name);
            self.size -= size_of_old;
            return Ok(());
        }
        let size_of_all = self.size - size_of_old + size_of_new;
        if size_of_all > MAX_SIZE_OF_CHANGES {
            return Err(Error::VariablesTooLarge);
        }
        // Otherwise it would keep the name as it was written before.
        self.variables.remove(&name);
        self.variables.insert(name, value.map(OsStr::to_owned));
        self.size = size_of_all;
        Ok(())
    }

    fn all(&self) -> Result<Vec<Vec<u8>>, Error> {
        let unchanged = env::vars_os().filter(|(name, _)| {
            let is_hidden = name.as_encoded_bytes().starts_with(b"=");
            !is_hidden && !self.variables.contains_key(&Name(name.clone()))
        });
        let changed = self.variables.iter();
        let changed = changed.filter_map(|(name, value)| Some((name.0.clone(), value.clone()?)));
        unchanged
            .chain(changed)
            .flat_map(|(name, value)| [name, value].map(os_text::into_bytes))
            .collect()
    }
}

/// Any other name would be read as another variable, or as none, or is longer than all variables together can be.
pub(crate) fn checked_name(name: &[u8]) -> Result<&OsStr, Error> {
    let is_too_long = name.len() > MAX_SIZE_OF_CHANGES;
    if name.is_empty() || is_too_long || name.contains(&b'=') || name.contains(&0) {
        return Err(Error::VariableName(shown(name)));
    }
    os_text::from_bytes(name)
}

pub(crate) fn checked_value<'a>(name: &OsStr, value: &'a [u8]) -> Result<&'a OsStr, Error> {
    if value.contains(&0) {
        return Err(Error::VariableValue(shown(name.as_encoded_bytes())));
    }
    os_text::from_bytes(value)
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::*;

    #[test]
    fn a_change_is_seen_and_a_wrong_name_or_value_refused() {
        let mut changes = Changes::NONE;
        changes.set(b"LUTE_PEARS", Some(b"3")).unwrap();
        assert_eq!(changes.get(b"LUTE_PEARS").unwrap().unwrap(), b"3");
        // Windows may have it by another name, such as `lute_pears`.
        let listed = changes.all().unwrap();
        let is_listed = |[name, value]: &[Vec<u8>; 2]| {
            let name = Name(os_text::from_bytes(name).unwrap().to_owned());
            name == Name("LUTE_PEARS".into()) && value == b"3"
        };
        assert!(listed.as_chunks().0.iter().any(is_listed));
        changes.set(b"LUTE_PEARS", None).unwrap();
        assert_eq!(changes.get(b"LUTE_PEARS").unwrap(), None);
        // Whoever runs the tests may have it.
        let is_kept = !changes.variables.is_empty();
        assert_eq!(is_kept, env::var_os("LUTE_PEARS").is_some());
        assert_eq!(changes.get(b"LUTE=PEARS").unwrap(), None);
        let long = "A".repeat(MAX_SIZE_OF_CHANGES + 1);
        for (name, value) in [
            (&*long, "3"),
            ("", "3"),
            ("A=B", "3"),
            ("A\0B", "3"),
            ("A", "3\0"),
        ] {
            let refused = changes
                .set(name.as_bytes(), Some(value.as_bytes()))
                .unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::InvalidInput);
            assert!(refused.to_string().len() < 1000);
        }
    }

    #[test]
    fn a_script_cannot_fill_the_memory_with_variables() {
        let mut changes = Changes::NONE;
        let value = vec![b'x'; MAX_SIZE_OF_CHANGES / 2];
        changes.set(b"LUTE_A", Some(&value)).unwrap();
        // It takes the place of the first one.
        changes.set(b"LUTE_A", Some(&value)).unwrap();
        let refused = changes.set(b"LUTE_B", Some(&value)).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::QuotaExceeded);
        changes.set(b"LUTE_A", Some(b"")).unwrap();
        let names =
            (0..MAX_SIZE_OF_CHANGES / OVERHEAD_OF_CHANGE).map(|number| format!("LUTE_{number}"));
        let mut results = names.map(|name| changes.set(name.as_bytes(), Some(b"")));
        assert!(results.any(|change| change.is_err()));
    }

    #[test]
    fn every_vm_sees_the_change_of_another() {
        std::thread::spawn(|| set(b"LUTE_PLUMS", Some(b"4")).unwrap())
            .join()
            .unwrap();
        assert_eq!(get(b"LUTE_PLUMS").unwrap().unwrap(), b"4");
    }
}
