use std::collections::BTreeSet;

use crate::{
    Error,
    lock::{Package, Packages},
    names::Dependencies,
    source::{Line, Source},
};

/// Chooses the packages of a project: from each [`ReleaseLine`](crate::release::ReleaseLine) the newest version that anyone names, and never a newer
/// one. So a new release changes no project, and there is nothing to search for. This is what Go does. What is no release
/// is there once for each way to name it.
///
/// `get` finds out about one version, and is asked once for each that anyone names.
pub fn select(
    wanted: &Dependencies,
    mut get: impl FnMut(&Source) -> Result<Package, Error>,
) -> Result<Packages, Error> {
    let mut asked = BTreeSet::new();
    let mut newest = Packages::new();
    let mut open: Vec<Source> = wanted.values().cloned().collect();
    while let Some(source) = open.pop() {
        if !asked.insert(source.clone()) {
            continue;
        }
        let package = get(&source)?;
        open.extend(package.dependencies.values().cloned());
        let line = source.line();
        let known = newest.get(&line);
        if known.is_none_or(|known| known.source.is_older_than(&source)) {
            newest.insert(line, package);
        }
    }

    // Only what the chosen versions need: an older version may have needed more. What it asked for still counts for the versions,
    // as in Go.
    //
    // Limit: nothing keeps the checksum of such an older version, so if its tag moves, it can ask for other versions the next time. The
    // changes in `neoc.lock` show that. The decision on packages says why the file does not have them.
    let mut selected = Packages::new();
    let mut open: Vec<Line> = wanted.values().map(Source::line).collect();
    while let Some(line) = open.pop() {
        if let Some(package) = newest.remove(&line) {
            open.extend(package.dependencies.values().map(Source::line));
            selected.insert(line, package);
        }
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// Selects from releases written as `a/pears@v1.0.0: a/plums@v1.0.0 a/figs@v1.0.0`.
    fn select_from(releases: &[&str], wanted: &[&str]) -> Vec<String> {
        let named = |releases: &mut dyn Iterator<Item = &str>| -> Dependencies {
            releases
                .enumerate()
                .map(|(index, release)| (format!("d{index}"), release.parse().unwrap()))
                .collect()
        };
        let packages: BTreeMap<Source, Package> = releases
            .iter()
            .map(|line| {
                let (release, dependencies) = line.split_once(':').unwrap();
                let source: Source = release.parse().unwrap();
                let package = Package {
                    source: source.clone(),
                    commit: None,
                    version: None,
                    checksum: String::new(),
                    starts_in_src: false,
                    dependencies: named(&mut dependencies.split_whitespace()),
                    native: BTreeMap::new(),
                };
                (source, package)
            })
            .collect();
        let selected = select(&named(&mut wanted.iter().copied()), |source| {
            Ok(packages[source].clone())
        })
        .unwrap();
        selected
            .values()
            .map(|package| package.source.to_string())
            .collect()
    }

    #[test]
    fn the_newest_that_anyone_names_wins() {
        let releases = [
            "a/pears@v1.0.0: a/plums@v1.4.0",
            "a/plums@v1.1.0:",
            "a/plums@v1.4.0:",
        ];
        assert_eq!(
            select_from(&releases, &["a/pears@v1.0.0", "a/plums@v1.1.0"]),
            ["a/pears@v1.0.0", "a/plums@v1.4.0"]
        );
    }

    #[test]
    fn incompatible_versions_are_there_side_by_side() {
        let releases = [
            "a/pears@v1.0.0: a/plums@v2.0.0",
            "a/plums@v1.1.0:",
            "a/plums@v2.0.0:",
        ];
        assert_eq!(
            select_from(&releases, &["a/pears@v1.0.0", "a/plums@v1.1.0"]),
            ["a/pears@v1.0.0", "a/plums@v1.1.0", "a/plums@v2.0.0"]
        );
    }

    #[test]
    fn what_only_an_older_version_needed_is_left_out() {
        let releases = [
            "a/pears@v1.0.0: a/figs@v1.0.0",
            "a/pears@v1.1.0:",
            "a/figs@v1.0.0:",
        ];
        assert_eq!(
            select_from(&releases, &["a/pears@v1.0.0", "a/pears@v1.1.0"]),
            ["a/pears@v1.1.0"]
        );
    }

    #[test]
    fn what_an_older_version_asked_for_still_counts() {
        let releases = [
            "a/pears@v1.0.0: a/figs@v1.2.0",
            "a/pears@v1.1.0: a/figs@v1.0.0",
            "a/figs@v1.0.0:",
            "a/figs@v1.2.0:",
        ];
        assert_eq!(
            select_from(&releases, &["a/pears@v1.0.0", "a/pears@v1.1.0"]),
            ["a/figs@v1.2.0", "a/pears@v1.1.0"]
        );
    }

    #[test]
    fn packages_can_need_each_other() {
        let releases = [
            "a/pears@v1.0.0: a/plums@v1.0.0",
            "a/plums@v1.0.0: a/pears@v1.0.0",
        ];
        assert_eq!(
            select_from(&releases, &["a/pears@v1.0.0"]),
            ["a/pears@v1.0.0", "a/plums@v1.0.0"]
        );
    }
}
