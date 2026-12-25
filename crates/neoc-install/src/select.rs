use std::collections::BTreeMap;

use crate::{
    Error,
    lock::{Package, Packages},
    names::Dependencies,
    release::{Release, ReleaseLine},
};

/// Chooses the packages of a project: from each [`ReleaseLine`] the newest version that anyone names, and never a newer
/// one. So a new release changes no project, and there is nothing to search for. This is what Go does.
///
/// `get` finds out about one version, and is asked once for each that anyone names.
pub fn select(
    wanted: &Dependencies,
    mut get: impl FnMut(&Release) -> Result<Package, Error>,
) -> Result<Packages, Error> {
    let mut known: BTreeMap<Release, Package> = BTreeMap::new();
    let mut newest: BTreeMap<ReleaseLine, Release> = BTreeMap::new();
    let mut open: Vec<Release> = wanted.values().cloned().collect();
    while let Some(release) = open.pop() {
        if known.contains_key(&release) {
            continue;
        }
        let package = get(&release)?;
        open.extend(package.dependencies.values().cloned());
        let chosen = newest
            .entry(release.release_line())
            .or_insert_with(|| release.clone());
        if chosen.version < release.version {
            *chosen = release.clone();
        }
        known.insert(release, package);
    }

    // Only what the chosen versions need: an older version may have needed more.
    let mut selected = Packages::new();
    let mut open: Vec<ReleaseLine> = wanted.values().map(Release::release_line).collect();
    while let Some(line) = open.pop() {
        if selected.contains_key(&line) {
            continue;
        }
        let package = known[&newest[&line]].clone();
        open.extend(package.dependencies.values().map(Release::release_line));
        selected.insert(line, package);
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Selects from releases written as `a/pears@v1.0.0: a/plums@v1.0.0 a/figs@v1.0.0`.
    fn select_from(releases: &[&str], wanted: &[&str]) -> Vec<String> {
        let named = |releases: &mut dyn Iterator<Item = &str>| -> Dependencies {
            releases
                .enumerate()
                .map(|(index, release)| (format!("d{index}"), release.parse().unwrap()))
                .collect()
        };
        let packages: BTreeMap<Release, Package> = releases
            .iter()
            .map(|line| {
                let (release, dependencies) = line.split_once(':').unwrap();
                let release: Release = release.parse().unwrap();
                let package = Package {
                    release: release.clone(),
                    checksum: String::new(),
                    dependencies: named(&mut dependencies.split_whitespace()),
                    native: BTreeMap::new(),
                };
                (release, package)
            })
            .collect();
        let selected = select(&named(&mut wanted.iter().copied()), |release| {
            Ok(packages[release].clone())
        })
        .unwrap();
        selected
            .values()
            .map(|package| package.release.to_string())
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
