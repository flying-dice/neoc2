//! Where a package and its parts are in a project.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use neoc_module::files as native_files;
pub use neoc_packages::{DEPTH, PACKAGES, RECORD};

use crate::{
    aliases::Aliases,
    checksum,
    lock::{Lock, Package, Packages},
    names::{Dependencies, ReservedAliases},
    source::Source,
    system,
};

/// How the paths to them start, from the project and from the aliases that neoc writes for a package: see [`folder_from_project`].
pub const FROM_PROJECT: &str = "./neoc_packages/";
pub const FROM_PACKAGE: &str = "../../../";
/// Which checks a package has passed. A new one gets the next number, so that packages from before are installed and checked again.
/// Since 2, no library was among the files in its archive. Those that belong to the release are downloaded apart from it.
const CHECKS: u32 = 2;

/// The folder for a package, from the project. In it are the aliases of the package, in a `.luaurc`, and next to that the
/// folder with its files: Luau looks for the aliases of an `init.luau` only outside of the folder that this is in.
pub fn folder_from_project(package: &Package) -> PathBuf {
    neoc_packages::from_project(&path_from_packages(package))
}

/// With `/` on every system. What can change gets a new folder when it does, except for a folder on this computer.
fn path_from_packages(package: &Package) -> String {
    let source = &package.source;
    let content = match source {
        Source::Release(release) => return neoc_packages::path_of_release(&release.to_string()),
        Source::Folder(_) => "",
        _ => package.commit.as_deref().unwrap_or(&package.checksum),
    };
    // An answer at the terminal is for this folder, so another library must not get into it.
    let native = package.native.iter();
    let native = native.map(|(system, checksum)| format!("\n{checksum}  {system}"));
    let native: String = native.collect();
    let id = checksum::of(format!("{}\n{content}{native}", source.text()).as_bytes());
    neoc_packages::path_of_other(&source.name(), &id[..neoc_packages::ID_LENGTH])
}

/// The folder with the files, in the folder for the package.
pub fn files_in(folder: &Path, source: &Source) -> PathBuf {
    folder.join(source.name())
}

/// The folder that `require` starts in, in the folder for the package.
pub fn starts_in(folder: &Path, package: &Package) -> PathBuf {
    let files = files_in(folder, &package.source);
    if package.starts_in_src {
        files.join("src")
    } else {
        files
    }
}

pub fn library_in(folder: &Path, source: &Source) -> PathBuf {
    files_in(folder, source).join(native_files::library())
}

/// Says what is in the folder for a package, once everything is.
pub fn write_record(folder: &Path, package: &Package) -> io::Result<()> {
    fs::write(folder.join(RECORD), record_of(package))
}

/// All that `neoc.lock` says about the package, which was compared with the package itself. So a package is installed again
/// whenever something about it is not the same any more, or neoc checks more than it did then.
pub fn record_of(package: &Package) -> String {
    let mut record = package.record();
    record += &format!("# Checks {CHECKS}\n");
    if matches!(package.source, Source::Folder(_)) {
        record += &format!("# Files {}\n", package.checksum);
    }
    if !package.native.is_empty() {
        record += &format!("# On {}\n", system::THIS);
    }
    record
}

/// The aliases for what the project names, without reserved names.
pub fn aliases_for_project(lock: &Lock, reserved: &ReservedAliases) -> Aliases {
    aliases_for(&lock.dependencies, &lock.packages, FROM_PROJECT, reserved)
}

/// The same for what a package names.
pub fn aliases_for_package(
    package: &Package,
    packages: &Packages,
    reserved: &ReservedAliases,
) -> Aliases {
    aliases_for(&package.dependencies, packages, FROM_PACKAGE, reserved)
}

/// `to_packages` leads to the folder of all packages.
fn aliases_for(
    dependencies: &Dependencies,
    packages: &Packages,
    to_packages: &str,
    reserved: &ReservedAliases,
) -> Aliases {
    let alias = |(name, wanted): (&String, &Source)| {
        // The lock file has a package for everything that anyone names.
        let package = &packages[&wanted.line()];
        let path = format!(
            "{to_packages}{}/{}{}",
            path_from_packages(package),
            package.source.name(),
            if package.starts_in_src { "/src" } else { "" }
        );
        (name.clone(), path)
    };
    let free = dependencies.iter().filter(|(name, _)| !reserved.has(name));
    free.map(alias).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn aliases_lead_to_the_folder_of_all_packages() {
        assert_eq!(FROM_PROJECT, format!("./{PACKAGES}/"));
        assert_eq!(FROM_PACKAGE, "../".repeat(DEPTH));
        for source in [
            "example/pears@v1.0.0-rc.1",
            "../pears",
            "git@example.com:pears.git",
        ] {
            let package = Package {
                source: source.parse().unwrap(),
                commit: None,
                version: None,
                checksum: String::new(),
                starts_in_src: false,
                dependencies: Dependencies::new(),
                native: BTreeMap::new(),
            };
            // So that `neoc` keeps to the names of the package.
            assert!(neoc_packages::is_package(&folder_from_project(&package)));
        }
    }

    #[test]
    fn an_archive_with_another_library_gets_another_folder() {
        let folder = |native: &[(&str, &str)]| {
            let native = native.iter();
            let native = native.map(|(system, sum)| ((*system).to_owned(), (*sum).to_owned()));
            folder_from_project(&Package {
                source: "../pears.tar.gz".parse().unwrap(),
                commit: None,
                version: None,
                checksum: "same".to_owned(),
                starts_in_src: false,
                dependencies: Dependencies::new(),
                native: native.collect(),
            })
        };
        let [one, other] = ["1", "2"].map(|checksum| folder(&[("system", checksum)]));
        assert_ne!(one, other);
        // Without one, the folder is the same as before archives could have any.
        let id = checksum::of(b"file:../pears.tar.gz\nsame");
        let id = &id[..neoc_packages::ID_LENGTH];
        let before = neoc_packages::from_project(&neoc_packages::path_of_other("pears", id));
        assert_eq!(folder(&[]), before);
    }

    /// Or else an update of neoc would move it, and the answers for its folder would not count any more.
    #[test]
    fn a_release_keeps_its_folder_whatever_its_libraries_are() {
        for checksum in [None, Some("1"), Some("2")] {
            let native = checksum.map(|checksum| ("system".to_owned(), checksum.to_owned()));
            let package = Package {
                source: "example/pears@v1.2.0".parse().unwrap(),
                commit: None,
                version: None,
                checksum: "same".to_owned(),
                starts_in_src: false,
                dependencies: Dependencies::new(),
                native: native.into_iter().collect(),
            };
            assert_eq!(
                folder_from_project(&package),
                Path::new("neoc_packages/github.com/example/pears@v1.2.0")
            );
        }
    }

    #[test]
    fn packages_can_be_lute_rust_and_std() {
        let reserved = ReservedAliases::parse(neoc_packages::installer::NEOC_ALIASES).unwrap();
        let source: Source = "example/runtime@v1.0.0".parse().unwrap();
        let names = ["lute", "neoc", "rust", "std"];
        let dependencies = names.map(|name| (name.to_owned(), source.clone()));
        let package = Package {
            source: source.clone(),
            commit: None,
            version: None,
            checksum: String::new(),
            starts_in_src: false,
            dependencies: dependencies.into(),
            native: BTreeMap::new(),
        };
        let lock = Lock {
            dependencies: package.dependencies.clone(),
            packages: [(source.line(), package.clone())].into(),
        };
        let of_project = aliases_for_project(&lock, &reserved);
        let expected = ["lute", "rust", "std"];
        assert!(of_project.keys().eq(expected), "{of_project:?}");
        let of_package = aliases_for_package(&package, &lock.packages, &reserved);
        assert!(of_package.keys().eq(expected), "{of_package:?}");
    }
}
