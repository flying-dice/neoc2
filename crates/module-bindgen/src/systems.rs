//! The systems that a plan is about, and how to name some of them in Rust source and to people.

use std::collections::BTreeSet;

/// What programs run on, with the names of Rust's `target_os` and `target_arch`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct System {
    pub os: String,
    pub arch: String,
}

pub type Systems = BTreeSet<System>;

/// What tells some systems apart from others.
enum Mark<'a> {
    Os(BTreeSet<&'a str>),
    Arch(BTreeSet<&'a str>),
    Both(&'a Systems),
}

/// The condition for `#[cfg(..)]`, or `None` if it would always hold.
pub fn condition(some: &Systems, all: &Systems) -> Option<String> {
    let is = |key: &str, names: BTreeSet<&str>| {
        any(names.iter().map(|name| format!("{key} = {name:?}")))
    };
    mark(some, all).map(|mark| match mark {
        Mark::Os(names) => is("target_os", names),
        Mark::Arch(names) => is("target_arch", names),
        Mark::Both(systems) => any(systems
            .iter()
            .map(|System { os, arch }| format!("all(target_os = {os:?}, target_arch = {arch:?})"))),
    })
}

/// As in "on linux and macos", or `None` for all systems.
pub fn restriction(some: &Systems, all: &Systems) -> Option<String> {
    let names: Vec<_> = match mark(some, all)? {
        Mark::Os(names) | Mark::Arch(names) => names.into_iter().map(str::to_owned).collect(),
        Mark::Both(systems) => systems
            .iter()
            .map(|System { os, arch }| format!("{os} with {arch}"))
            .collect(),
    };
    Some(format!("on {}", names.join(" and ")))
}

/// `some` must be systems of `all`, and at least one.
fn mark<'a>(some: &'a Systems, all: &Systems) -> Option<Mark<'a>> {
    debug_assert!(!some.is_empty() && some.is_subset(all));
    if some == all {
        return None;
    }
    let os: BTreeSet<_> = some.iter().map(|system| &*system.os).collect();
    let arch: BTreeSet<_> = some.iter().map(|system| &*system.arch).collect();
    let is_enough = |has_mark: &dyn Fn(&System) -> bool| {
        all.iter()
            .all(|system| has_mark(system) == some.contains(system))
    };
    Some(if is_enough(&|system| os.contains(&*system.os)) {
        Mark::Os(os)
    } else if is_enough(&|system| arch.contains(&*system.arch)) {
        Mark::Arch(arch)
    } else {
        Mark::Both(some)
    })
}

fn any(conditions: impl Iterator<Item = String>) -> String {
    let conditions: Vec<_> = conditions.collect();
    match conditions.as_slice() {
        [only] => only.clone(),
        all => format!("any({})", all.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn systems(names: &[(&str, &str)]) -> Systems {
        let system = |&(os, arch): &(&str, &str)| System {
            os: os.to_owned(),
            arch: arch.to_owned(),
        };
        names.iter().map(system).collect()
    }

    #[test]
    fn the_os_tells_them_apart_or_else_the_processor_or_else_both() {
        let all = [
            ("linux", "arm"),
            ("linux", "x86"),
            ("macos", "arm"),
            ("macos", "x86"),
            ("windows", "x86"),
        ];
        let all_systems = systems(&all);
        for (some, expected, words) in [
            (&all[..2], r#"target_os = "linux""#, "on linux"),
            (
                &all[..4],
                r#"any(target_os = "linux", target_os = "macos")"#,
                "on linux and macos",
            ),
            (&[all[0], all[2]], r#"target_arch = "arm""#, "on arm"),
            (
                &all[1..2],
                r#"all(target_os = "linux", target_arch = "x86")"#,
                "on linux with x86",
            ),
        ] {
            let some = systems(some);
            assert_eq!(condition(&some, &all_systems).as_deref(), Some(expected));
            assert_eq!(restriction(&some, &all_systems).as_deref(), Some(words));
        }
        assert_eq!(condition(&all_systems, &all_systems), None);
    }
}
