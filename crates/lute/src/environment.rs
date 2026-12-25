//! The environment variables that scripts see, and that the programs they start get.
//!
//! What a script changes is kept here, and does not change the environment of this process. Rust calls that unsafe,
//! because another thread can read it meanwhile. The changes belong to a thread, because `neoc` gives each VM a thread of
//! its own, which ends with it. So no script gets those of another VM.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    process::Command,
};

use crate::{error::Error, os_text};

/// What a script has changed.
struct Changes {
    /// By the [`key`] of the name.
    variables: BTreeMap<OsString, Change>,
    /// Of all of them together.
    size: usize,
}

struct Change {
    /// As the script wrote it.
    name: OsString,
    /// `None` if it was removed.
    value: Option<OsString>,
}

/// For all changes together. No system gives a program as much in its variables.
const MAX_SIZE_OF_CHANGES: usize = 64 << 20;

/// More than what the map and the system need for a change besides its texts.
const OVERHEAD_OF_CHANGE: usize = 256;

/// How much memory a change takes, so that many short ones count too.
fn size_of_change(name: &OsStr, value: Option<&OsStr>) -> usize {
    // The name and its key, where two bytes can become three.
    3 * name.len() + value.map_or(0, OsStr::len) + OVERHEAD_OF_CHANGE
}

impl Change {
    fn size(&self) -> usize {
        size_of_change(&self.name, self.value.as_deref())
    }
}

thread_local! {
    static CHANGES: RefCell<Changes> = const {
        RefCell::new(Changes {
            variables: BTreeMap::new(),
            size: 0,
        })
    };
}

/// Nothing if there is no such variable.
pub fn get(name: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    // The system would take a name with a `=` for the start of another variable.
    let Ok(name) = checked_name(name) else {
        return Ok(None);
    };
    value(name).map(os_text::into_bytes).transpose()
}

/// Sets a variable, or removes it if there is no value. Remembers it only if it then differs from the one of the process.
pub fn set(name: &[u8], value: Option<&[u8]>) -> Result<(), Error> {
    let name = checked_name(name)?.to_owned();
    let value = value.map(|value| checked_value(&name, value)).transpose()?;
    CHANGES.with_borrow_mut(|changes| {
        let key = key(&name);
        let before = changes.variables.get(&key).map_or(0, Change::size);
        if value == env::var_os(&name).as_deref() {
            changes.variables.remove(&key);
            changes.size -= before;
            return Ok(());
        }
        let size = changes.size - before + size_of_change(&name, value);
        if size > MAX_SIZE_OF_CHANGES {
            return Err(Error::TooManyVariables);
        }
        let value = value.map(OsStr::to_owned);
        changes.variables.insert(key, Change { name, value });
        changes.size = size;
        Ok(())
    })
}

/// Every variable: each name, and behind it the value. Without those that Windows hides, such as `=C:`, because
/// [`get`] and [`set`] do not take their names, and neither does a new program.
pub fn all() -> Result<Vec<Vec<u8>>, Error> {
    CHANGES.with_borrow(|changes| {
        let unchanged = env::vars_os().filter(|(name, _)| {
            let is_hidden = name.as_encoded_bytes().starts_with(b"=");
            !is_hidden && !changes.variables.contains_key(&key(name))
        });
        let changed = changes
            .variables
            .values()
            .filter_map(|change| Some((change.name.clone(), change.value.clone()?)));
        unchanged
            .chain(changed)
            .flat_map(|(name, value)| [name, value].map(os_text::into_bytes))
            .collect()
    })
}

pub(crate) fn value(name: &OsStr) -> Option<OsString> {
    CHANGES.with_borrow(|changes| match changes.variables.get(&key(name)) {
        Some(change) => change.value.clone(),
        None => env::var_os(name),
    })
}

/// Gives the program what scripts see, and on top of it these variables: each name, and behind it the value.
pub(crate) fn give_to(command: &mut Command, extra_variables: &[&[u8]]) -> Result<(), Error> {
    CHANGES.with_borrow(|changes| {
        for Change { name, value } in changes.variables.values() {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
    });
    let (variables, rest) = extra_variables.as_chunks();
    if let [name] = rest {
        return Err(Error::VariableWithoutValue(shown(name)));
    }
    for [name, value] in variables {
        let name = checked_name(name)?;
        command.env(name, checked_value(name, value)?);
    }
    Ok(())
}

/// Any other name would be read as another variable, or as none.
fn checked_name(name: &[u8]) -> Result<&OsStr, Error> {
    if name.is_empty() || name.contains(&b'=') || name.contains(&0) {
        return Err(Error::VariableName(shown(name)));
    }
    os_text::from_bytes(name)
}

fn checked_value<'a>(name: &OsStr, value: &'a [u8]) -> Result<&'a OsStr, Error> {
    if value.contains(&0) {
        return Err(Error::VariableValue(name.to_string_lossy().into_owned()));
    }
    os_text::from_bytes(value)
}

fn shown(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// The same for all names of one variable: Windows does not tell `Path` from `PATH`.
fn key(name: &OsStr) -> OsString {
    match name.to_str() {
        Some(name) if cfg!(windows) => name.chars().map(upper_case).collect::<String>().into(),
        _ => name.to_owned(),
    }
}

/// As Windows does it, which leaves a letter as it is if it would become several, such as `ß`, or if it takes two units of
/// UTF-16.
fn upper_case(letter: char) -> char {
    if letter.len_utf16() > 1 {
        return letter;
    }
    let mut letters = letter.to_uppercase();
    match (letters.next(), letters.next()) {
        (Some(upper), None) => upper,
        _ => letter,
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
        // Windows may have it by another name, such as `lute_pears`.
        let listed = all().unwrap();
        let is_listed = |[name, value]: &[Vec<u8>; 2]| {
            key(os_text::from_bytes(name).unwrap()) == "LUTE_PEARS" && value == b"3"
        };
        assert!(listed.as_chunks().0.iter().any(is_listed));
        set(b"LUTE_PEARS", None).unwrap();
        assert_eq!(get(b"LUTE_PEARS").unwrap(), None);
        // Whoever runs the tests may have it.
        let is_kept = CHANGES.with_borrow(|changes| !changes.variables.is_empty());
        assert_eq!(is_kept, env::var_os("LUTE_PEARS").is_some());
        assert_eq!(get(b"LUTE=PEARS").unwrap(), None);
        for (name, value) in [("", "3"), ("A=B", "3"), ("A\0B", "3"), ("A", "3\0")] {
            let refused = set(name.as_bytes(), Some(value.as_bytes())).unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::InvalidInput, "{name:?}");
        }
    }

    #[test]
    fn a_script_cannot_fill_the_memory_with_variables() {
        let value = vec![b'x'; MAX_SIZE_OF_CHANGES / 2];
        set(b"LUTE_A", Some(&value)).unwrap();
        // It takes the place of the first one.
        set(b"LUTE_A", Some(&value)).unwrap();
        let refused = set(b"LUTE_B", Some(&value)).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::QuotaExceeded);
        set(b"LUTE_A", Some(b"")).unwrap();
        let names =
            (0..MAX_SIZE_OF_CHANGES / OVERHEAD_OF_CHANGE).map(|number| format!("LUTE_{number}"));
        let mut changes = names.map(|name| set(name.as_bytes(), Some(b"")));
        assert!(changes.any(|change| change.is_err()));
    }

    /// On Windows, also in a console that has hidden ones.
    #[test]
    fn a_program_takes_every_variable_that_is_listed() {
        let mut command = Command::new("no such program");
        let variables = all().unwrap();
        let variables: Vec<_> = variables.iter().map(Vec::as_slice).collect();
        give_to(&mut command, &variables).unwrap();
    }

    #[test]
    fn a_program_gets_no_wrong_variable() {
        let mut command = Command::new("no such program");
        for variables in [&["A=B", "3"][..], &["A", "3\0"], &["A", "3", "B"]] {
            let variables: Vec<_> = variables.iter().map(|text| text.as_bytes()).collect();
            let refused = give_to(&mut command, &variables).unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::InvalidInput, "{variables:?}");
        }
    }

    #[test]
    fn only_one_letter_becomes_one_letter() {
        assert_eq!(['a', 'ä', 'ß', '1'].map(upper_case), ['A', 'Ä', 'ß', '1']);
    }
}
