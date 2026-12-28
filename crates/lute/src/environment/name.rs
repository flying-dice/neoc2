use std::ffi::OsString;
#[cfg(windows)]
use std::{cmp::Ordering, iter, process::Command};

/// The name of a variable, as the script wrote it. Two that the system takes for the same are equal.
#[cfg_attr(not(windows), derive(PartialEq, Eq, PartialOrd, Ord))]
pub(super) struct Name(pub(super) OsString);

/// Windows does not tell `Path` from `PATH`. It compares two names unit by unit of UTF-16, each as its upper case.
#[cfg(windows)]
impl Ord for Name {
    fn cmp(&self, other: &Self) -> Ordering {
        use std::os::windows::ffi::OsStrExt;

        /// How many units the system gets behind the first that differ.
        const MORE_UNITS: usize = 255;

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
            // In parts, so that a long name is not copied for a difference at its start. Both parts must have
            // the same limit, or a name could seem to end before the other.
            let order = compare_as_system(
                iter::once(unit)
                    .chain(units.by_ref().take(MORE_UNITS))
                    .collect(),
                iter::once(other)
                    .chain(others.by_ref().take(MORE_UNITS))
                    .collect(),
            );
            if order.is_ne() {
                return order;
            }
        }
    }
}

/// Which letters are the same differs between the versions of Windows, and only [`Command`] tells it without unsafe code:
/// it keeps variables in the order of their names, and each only once. Rust does not promise that order. If it ever changes,
/// `names_have_an_order` fails on Windows.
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

#[cfg(test)]
mod tests {
    use super::*;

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
