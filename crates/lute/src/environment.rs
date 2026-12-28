//! The environment variables that scripts see, and give to the programs they start.
//!
//! They are one for the whole program, as in Lute, so every VM in it sees what another one has changed. What a script
//! changes is kept here, and does not change the environment of this process: Rust calls that unsafe, because another thread
//! can read it meanwhile.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    sync::{Mutex, PoisonError},
};

use name::Name;

use crate::{
    error::{Error, shown},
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

/// Whether scripts have changed one with such a name.
pub(crate) fn has_changed(is_meant: impl Fn(&[u8]) -> bool) -> bool {
    with_changes(|changes| {
        let mut names = changes.variables.keys();
        names.any(|name| is_meant(name.0.as_encoded_bytes()))
    })
}

/// Every variable: each name, and behind it the value.
pub fn all() -> Vec<Vec<u8>> {
    with_changes(|changes| changes.all())
}

/// The shell that the variables name, if they do: `COMSPEC` does on Windows, and elsewhere `SHELL`. As in Lute, one with a path of 1024 bytes or more
/// does not count.
pub fn shell() -> Result<Option<Vec<u8>>, Error> {
    let shell = get(if cfg!(windows) { b"COMSPEC" } else { b"SHELL" })?;
    Ok(shell.filter(|path| path.len() < 1024))
}

/// Every variable for a program that also gets these, or nothing if it has the same ones as this program.
pub(crate) fn changed_with(more: &[(Cow<OsStr>, Cow<OsStr>)]) -> Option<Vec<(OsString, OsString)>> {
    let mut all = with_changes(|changes| {
        let is_unchanged = changes.variables.is_empty() && more.is_empty();
        (!is_unchanged).then(|| changes.pairs().collect::<Vec<_>>())
    })?;
    let more = more.iter();
    all.extend(more.map(|(name, value)| (name.clone().into_owned(), value.clone().into_owned())));
    Some(all)
}

impl Changes {
    const NONE: Self = Self {
        variables: BTreeMap::new(),
        size: 0,
    };

    fn get(&self, name: &[u8]) -> Result<Option<Vec<u8>>, Error> {
        // The system would take a name with a `=` for the start of another variable.
        if !can_be_name(name) {
            return Ok(None);
        }
        let name = os_text::from_bytes(name).ok_or_else(|| Error::UnknownVariable(shown(name)))?;
        let name = Name(name.into_owned());
        let changed = self.variables.get(&name).cloned();
        let value = changed.unwrap_or_else(|| env::var_os(&name.0));
        Ok(value.map(os_text::into_bytes))
    }

    /// Remembers it only if it then differs from the one of the process.
    fn set(&mut self, name: &[u8], value: Option<&[u8]>) -> Result<(), Error> {
        let name = checked_name(name)?;
        if value.is_some_and(|value| value.len() > MAX_SIZE_OF_CHANGES) {
            return Err(Error::VariablesTooLarge);
        }
        let value = value.map(|value| checked_value(&name, value)).transpose()?;
        let is_unchanged = value == env::var_os(&name);
        let size_of_new = size_of_change(&name, value.as_deref());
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
        self.variables.insert(name, value);
        self.size = size_of_all;
        Ok(())
    }

    fn all(&self) -> Vec<Vec<u8>> {
        self.pairs()
            .flat_map(|(name, value)| [name, value].map(os_text::into_bytes))
            .collect()
    }

    fn pairs(&self) -> impl Iterator<Item = (OsString, OsString)> {
        let unchanged =
            env::vars_os().filter(|(name, _)| !self.variables.contains_key(&Name(name.clone())));
        let changed = self.variables.iter();
        let changed = changed.filter_map(|(name, value)| Some((name.0.clone(), value.clone()?)));
        unchanged.chain(changed)
    }
}

/// Any other name would be read as another variable, or as none, or is longer than all variables together can be.
fn can_be_name(name: &[u8]) -> bool {
    // Windows itself has some that start with it, such as `=C:`.
    let rest = if cfg!(windows) {
        name.get(1..)
    } else {
        Some(name)
    };
    let has_end = rest.is_some_and(|rest| rest.contains(&b'='));
    !name.is_empty() && name.len() <= MAX_SIZE_OF_CHANGES && !has_end && !name.contains(&0)
}

fn checked_name(name: &[u8]) -> Result<OsString, Error> {
    let checked = can_be_name(name)
        .then(|| os_text::from_bytes(name))
        .flatten();
    let checked = checked.ok_or_else(|| Error::VariableName(shown(name)))?;
    Ok(checked.into_owned())
}

fn checked_value(name: &OsStr, value: &[u8]) -> Result<OsString, Error> {
    let shown_name = || shown(name.as_encoded_bytes());
    if value.contains(&0) {
        return Err(Error::VariableValue(shown_name()));
    }
    // Lute says the same about a name.
    let value = os_text::from_bytes(value).ok_or_else(|| Error::VariableName(shown_name()))?;
    Ok(value.into_owned())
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
        let listed = changes.all();
        let is_listed = |[name, value]: &[Vec<u8>; 2]| {
            let name = Name(os_text::from_bytes(name).unwrap().into_owned());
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
