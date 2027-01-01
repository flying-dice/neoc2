//! Where packages are in a project, what a `neoc.json` asks to allow, and how a manifest is read: what `neoc install` and `neoc` must both
//! know. Also [how a new project is written](new_files), which `neoc` and `neocloud` share. It is a small crate, so that `neoc` does not start
//! later for what only an installation needs.

pub mod allow_list;

pub mod installer;
pub mod luau_data;
pub mod new_files;

use std::path::{Path, PathBuf};

/// The folder of all packages, next to the manifest.
pub const PACKAGES: &str = "neoc_packages";
/// How many folders are around a package in [`PACKAGES`], with its own: the host, the owner, and the name with the version.
pub const DEPTH: usize = 3;

/// In the folder for a package, has what `neoc.lock` said about it when it was installed. `neoc install` writes it once everything is there, so
/// a folder without it is not from there.
pub const RECORD: &str = ".installed";

const HOST: &str = "github.com";
/// In the place of the host, for packages from anywhere else.
const OTHER: &str = "other";
/// Of what tells a package from others with its name, in hexadecimal digits.
pub const ID_LENGTH: usize = 16;

/// In bytes. A larger file could use up the memory, because each `1,` in it becomes a value.
pub const LARGEST: usize = 1 << 20;

/// Refuses a file that is too large to be parsed, as JSON or as Luau.
pub fn check_parsable(file: &str) -> Result<(), String> {
    if file.len() > LARGEST {
        return Err(format!("it is larger than {LARGEST} bytes"));
    }
    Ok(())
}

/// The path to the folder for a release such as `example/pears@v1.2.0` from [`PACKAGES`], with `/` on every system.
pub fn path_of_release(release: &str) -> String {
    format!("{HOST}/{release}")
}

/// The same for a package that is no release on GitHub. `id` has [`ID_LENGTH`] hexadecimal digits in lower case.
pub fn path_of_other(name: &str, id: &str) -> String {
    format!("{OTHER}/{name}/{name}@{id}")
}

/// From the project, for a path from [`PACKAGES`].
pub fn from_project(path: &str) -> PathBuf {
    Path::new(PACKAGES).join(path)
}

/// The same path for each version of a package, from the path of its folder. It only tells packages from each other: neoc never makes a folder
/// with this path. `None` if [`is_package`] says that it is no package.
pub fn path_without_version(folder: &Path) -> Option<PathBuf> {
    package_name(folder).map(|name| folder.with_file_name(name))
}

/// Whether this path is the one of a package, as `neoc_packages/github.com/example/pears@v1.2.0`. In upper and lower case, because some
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
    let (name, version) = package.to_str()?.split_once('@')?;
    let is_version = (host.eq_ignore_ascii_case(HOST) && is_tag(version))
        || (host.eq_ignore_ascii_case(OTHER) && is_id(version));
    let is_in_packages = packages.eq_ignore_ascii_case(PACKAGES);
    (is_in_packages && can_be_package(name) && is_version).then_some(name)
}

/// Whether this is the folder of a package that is a release on GitHub. All versions of one are of one source, unlike other
/// packages with one name.
pub fn is_release(folder: &Path) -> bool {
    let host = folder.iter().rev().nth(2);
    is_package(folder) && host.is_some_and(|host| host.eq_ignore_ascii_case(HOST))
}

/// Whether a repository with this name can be a package. neoc has files of its own next to the folder, which begin with a dot.
pub fn can_be_package(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.')
}

fn is_id(text: &str) -> bool {
    text.len() == ID_LENGTH && text.bytes().all(|byte| byte.is_ascii_hexdigit())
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

    fn folder_of(release: &str) -> PathBuf {
        from_project(&path_of_release(release))
    }

    #[test]
    fn a_package_from_elsewhere_is_known_too() {
        let folder = from_project(&path_of_other("pears", "0123456789abcdef"));
        assert!(!is_release(&folder));
        assert!(is_release(&folder_of("example/pears@v1.2.0")));
        assert_eq!(folder.iter().count(), DEPTH + 1);
        assert!(is_package(&folder));
        for version in ["v1.2.0", "0123456789abcde", "0123456789abcdeg"] {
            assert!(!is_package(
                &folder.with_file_name(format!("pears@{version}"))
            ));
        }
    }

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
}
