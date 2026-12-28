//! Where packages are in a project. `neoc install` puts them there, and `neoc` must know a package when it loads one. It is a crate
//! without dependencies, so that `neoc` does not start later for what only an installation needs.

use std::path::{Path, PathBuf};

/// The folder of all packages, next to the manifest.
pub const PACKAGES: &str = "neoc_packages";
/// How many folders are around a package in [`PACKAGES`], with its own: the host, the owner, and the name with the version.
pub const DEPTH: usize = 3;

const HOST: &str = "github.com";

/// The path to the folder for a release such as `example/pears@v1.2.0`, from the project.
pub fn folder_of(release: &str) -> PathBuf {
    Path::new(PACKAGES).join(path_from_packages(release))
}

/// The same from [`PACKAGES`], with `/` on every system.
pub fn path_from_packages(release: &str) -> String {
    format!("{HOST}/{release}")
}

/// The same path for each version of a package, from the path of its folder. It only tells packages from each other: neoc never makes a folder
/// with this path. `None` if [`is_package`] says that it is no package.
pub fn path_without_version(folder: &Path) -> Option<PathBuf> {
    package_name(folder).map(|name| folder.with_file_name(name))
}

/// Whether this path is one of [`folder_of`], as `neoc_packages/github.com/example/pears@v1.2.0`. In upper and lower case, because some
/// systems find it by both.
///
/// Limit: nothing on the disk is looked at. A folder that somebody has made by hand counts too if it looks like one, also with a name
/// that no package can have. Everything in [`PACKAGES`] belongs to neoc, and whoever puts something there must expect that.
pub fn is_package(folder: &Path) -> bool {
    package_name(folder).is_some()
}

fn package_name(folder: &Path) -> Option<&str> {
    let mut names = folder.iter().rev();
    let (Some(package), Some(_owner), Some(host), Some(packages)) =
        (names.next(), names.next(), names.next(), names.next())
    else {
        return None;
    };
    let is_in_packages = packages.eq_ignore_ascii_case(PACKAGES) && host.eq_ignore_ascii_case(HOST);
    let (name, tag) = package.to_str()?.split_once('@')?;
    (is_in_packages && can_be_package(name) && is_tag(tag)).then_some(name)
}

/// Whether a repository with this name can be a package. neoc has files of its own next to the folder, which begin with a dot.
pub fn can_be_package(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.')
}

/// Whether this is a version such as `v1.2.0` or `v1.2.0-rc.1`. What is behind the `-` can be anything.
fn is_tag(tag: &str) -> bool {
    let Some(version) = tag.strip_prefix(['v', 'V']) else {
        return false;
    };
    let numbers = version
        .split_once('-')
        .map_or(version, |(numbers, _)| numbers);
    let is_number = |part: &str| {
        let has_digits_only = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
        has_digits_only && (part == "0" || !part.starts_with('0'))
    };
    numbers.split('.').count() == 3 && numbers.split('.').all(is_number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_known_by_its_folder() {
        for release in ["example/pears@v1.2.0", "a/b.c@v0.0.10-rc.1", "A/B@V1.2.0"] {
            let folder = folder_of(release);
            assert!(is_package(&folder), "{release}");
            assert!(is_package(&Path::new("/shop").join(&folder)), "{release}");
            assert_eq!(folder.iter().count(), DEPTH + 1);
            let (repository, _) = release.split_once('@').unwrap();
            assert_eq!(path_without_version(&folder), Some(folder_of(repository)));
        }
        assert_eq!(path_without_version(Path::new("/shop/pears")), None);
        assert!(is_package(Path::new("Neoc_Packages/GitHub.com/a/b@v1.2.0")));
    }

    #[test]
    fn another_folder_is_no_package() {
        for release in [
            "example/pears",
            "example/pears@vendor",
            "example/pears@v1.2",
            "example/pears@v1.2.0.1",
            "example/pears@v1..0",
            "example/pears@v01.2.3",
            "example/pears@v1.2.00",
            "example/pears@1.2.0",
            "example/@v1.2.0",
            "example/.github@v1.2.0",
            "example/pears@v1.2.0/pears",
            "example",
        ] {
            assert!(!is_package(&folder_of(release)), "{release}");
        }
        for folder in ["", "a/b@v1.2.0", "packages/github.com/a/b@v1.2.0"] {
            assert!(!is_package(Path::new(folder)), "{folder}");
        }
    }

    #[test]
    fn cache_trial_preserves_the_version_in_a_package_path() {
        let release = "owner/fruit@v2.0.0-rc.1";
        assert_eq!(
            path_from_packages(release),
            "github.com/owner/fruit@v2.0.0-rc.1"
        );
    }
}
