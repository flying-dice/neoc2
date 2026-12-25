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
#[cfg(windows)]
use std::{cmp::Ordering, iter};

use crate::{error::Error, os_text};

/// What a script has changed.
struct Changes {
    /// The value of each, or `None` if it was removed.
    variables: BTreeMap<Name, Option<OsString>>,
    /// Of all of them together.
    size: usize,
}

/// The name of a variable, as the script wrote it. Two that the system takes for the same are equal.
#[cfg_attr(not(windows), derive(PartialEq, Eq, PartialOrd, Ord))]
struct Name(OsString);

/// Windows does not tell `Path` from `PATH`. It compares two names unit by unit of UTF-16, each as its upper case.
#[cfg(windows)]
impl Ord for Name {
    fn cmp(&self, other: &Self) -> Ordering {
        use std::os::windows::ffi::OsStrExt;

        let mut units = self.0.encode_wide();
        let mut others = other.0.encode_wide();
        loop {
            let (unit, other) = match (units.next(), others.next()) {
                (Some(unit), Some(other)) => (unit, other),
                (unit, other) => return unit.is_some().cmp(&other.is_some()),
            };
            // Most names differ in ASCII, where every version of Windows says the same. The system takes far longer to ask.
            let [upper, other_upper] = [unit, other].map(|unit| match u8::try_from(unit) {
                Ok(byte) => byte.to_ascii_uppercase().into(),
                Err(_) => unit,
            });
            if upper == other_upper {
                continue;
            }
            if upper < 128 && other_upper < 128 {
                return upper.cmp(&other_upper);
            }
            // In parts, so that a long name is not copied for a difference at its start.
            let order = compare_as_system(
                iter::once(unit).chain(units.by_ref().take(255)).collect(),
                iter::once(other).chain(others.by_ref().take(255)).collect(),
            );
            if order.is_ne() {
                return order;
            }
        }
    }
}

/// Which letters are the same differs between the versions of Windows, and only [`Command`] tells it without unsafe code:
/// it keeps variables in the order of their names, and each only once.
#[cfg(windows)]
fn compare_as_system(name: Vec<u16>, other: Vec<u16>) -> Ordering {
    use std::os::windows::ffi::OsStringExt;

    let [name, other] = [name, other].map(|units| OsString::from_wide(&units));
    let mut both = Command::new("");
    both.env(&name, "").env(&other, "");
    let mut names = both.get_envs().map(|(name, _)| name);
    let first = names.next();
    match names.next() {
        None => Ordering::Equal,
        Some(_) if first == Some(&name) => Ordering::Less,
        Some(_) => Ordering::Greater,
    }
}

#[cfg(windows)]
impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(windows)]
impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

#[cfg(windows)]
impl Eq for Name {}

/// For all changes together. No system gives a program as much in its variables.
const MAX_SIZE_OF_CHANGES: usize = 64 << 20;

/// More than what the map and the system need for a change besides its texts.
const OVERHEAD_OF_CHANGE: usize = 256;

/// How much memory a change takes, so that many short ones count too.
fn size_of_change(name: &OsStr, value: Option<&OsStr>) -> usize {
    name.len() + value.map_or(0, OsStr::len) + OVERHEAD_OF_CHANGE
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
        let is_unchanged = value == env::var_os(&name).as_deref();
        let size_of_new = size_of_change(&name, value);
        let name = Name(name);
        let before = changes.variables.get_key_value(&name);
        let before = before.map_or(0, |(name, value)| size_of_change(&name.0, value.as_deref()));
        if is_unchanged {
            changes.variables.remove(&name);
            changes.size -= before;
            return Ok(());
        }
        let size_of_all = changes.size - before + size_of_new;
        if size_of_all > MAX_SIZE_OF_CHANGES {
            return Err(Error::TooManyVariables);
        }
        // Otherwise it would keep the name as it was written before.
        changes.variables.remove(&name);
        changes.variables.insert(name, value.map(OsStr::to_owned));
        changes.size = size_of_all;
        Ok(())
    })
}

/// Every variable: each name, and behind it the value. Without those that Windows hides, such as `=C:`, because
/// [`get`] and [`set`] do not take their names, and neither does a new program.
pub fn all() -> Result<Vec<Vec<u8>>, Error> {
    CHANGES.with_borrow(|changes| {
        let unchanged = env::vars_os().filter(|(name, _)| {
            let is_hidden = name.as_encoded_bytes().starts_with(b"=");
            !is_hidden && !changes.variables.contains_key(&Name(name.clone()))
        });
        let changed = changes.variables.iter();
        let changed = changed.filter_map(|(name, value)| Some((name.0.clone(), value.clone()?)));
        unchanged
            .chain(changed)
            .flat_map(|(name, value)| [name, value].map(os_text::into_bytes))
            .collect()
    })
}

pub(crate) fn value(name: &OsStr) -> Option<OsString> {
    CHANGES.with_borrow(|changes| {
        let changed = changes.variables.get(&Name(name.to_owned())).cloned();
        changed.unwrap_or_else(|| env::var_os(name))
    })
}

/// Gives the program what scripts see, and on top of it these variables: each name, and behind it the value.
pub(crate) fn give_to(command: &mut Command, extra_variables: &[&[u8]]) -> Result<(), Error> {
    CHANGES.with_borrow(|changes| {
        for (name, value) in &changes.variables {
            match value {
                Some(value) => command.env(&name.0, value),
                None => command.env_remove(&name.0),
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

/// Any other name would be read as another variable, or as none, or is longer than all variables together can be.
fn checked_name(name: &[u8]) -> Result<&OsStr, Error> {
    let is_too_long = name.len() > MAX_SIZE_OF_CHANGES;
    if name.is_empty() || is_too_long || name.contains(&b'=') || name.contains(&0) {
        return Err(Error::VariableName(shown(name)));
    }
    os_text::from_bytes(name)
}

fn checked_value<'a>(name: &OsStr, value: &'a [u8]) -> Result<&'a OsStr, Error> {
    if value.contains(&0) {
        return Err(Error::VariableValue(shown(name.as_encoded_bytes())));
    }
    os_text::from_bytes(value)
}

/// For an error, so only the start of a long one.
fn shown(name: &[u8]) -> String {
    const MAX_SIZE: usize = 256;

    let start = &name[..name.len().min(MAX_SIZE)];
    let dots = if start.len() < name.len() { "..." } else { "" };
    String::from_utf8_lossy(start).into_owned() + dots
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
            let name = Name(os_text::from_bytes(name).unwrap().to_owned());
            name == Name("LUTE_PEARS".into()) && value == b"3"
        };
        assert!(listed.as_chunks().0.iter().any(is_listed));
        set(b"LUTE_PEARS", None).unwrap();
        assert_eq!(get(b"LUTE_PEARS").unwrap(), None);
        // Whoever runs the tests may have it.
        let is_kept = CHANGES.with_borrow(|changes| !changes.variables.is_empty());
        assert_eq!(is_kept, env::var_os("LUTE_PEARS").is_some());
        assert_eq!(get(b"LUTE=PEARS").unwrap(), None);
        let long = "A".repeat(MAX_SIZE_OF_CHANGES + 1);
        for (name, value) in [
            (&*long, "3"),
            ("", "3"),
            ("A=B", "3"),
            ("A\0B", "3"),
            ("A", "3\0"),
        ] {
            let refused = set(name.as_bytes(), Some(value.as_bytes())).unwrap_err();
            assert_eq!(refused.kind(), ErrorKind::InvalidInput);
            assert!(refused.to_string().len() < 1000);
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
    fn names_have_an_order() {
        let is_less = |one: &str, other: &str| Name(one.into()) < Name(other.into());
        assert!(is_less("PEARS", "PLUMS") && !is_less("PLUMS", "PEARS"));
        assert!(is_less("PEAR", "PEARS") && is_less("PEARS", "PLÄTZE"));
        let long = ["ä".repeat(1_000_000), "Ä".repeat(1_000_000)];
        for (name, other) in [
            ("pears", "PEARS"),
            ("Plätze", "PLÄTZE"),
            (&long[0], &long[1]),
        ] {
            assert_eq!(Name(name.into()) == Name(other.into()), cfg!(windows));
        }
        assert!(is_less("PLÄTZE A", "PLäTZE B") && !is_less("PLäTZE B", "PLÄTZE A"));
        assert!(Name("Maße".into()) != Name("MASSE".into()));
    }
}
