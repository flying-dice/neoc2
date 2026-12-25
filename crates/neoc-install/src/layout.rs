//! Where a package and its parts are in a project.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use neoc_module::files::library;

use crate::{
    aliases::Aliases,
    lock::{Package, Packages},
    names::{Dependencies, is_taken},
    release::Release,
    system,
};

/// Where packages are, next to the manifest. All of it belongs to neoc.
pub const PACKAGES: &str = "neoc_packages";
/// How the paths to them start, from the project and from the aliases that neoc writes for a package: see [`folder_from_project`].
pub const FROM_PROJECT: &str = "./neoc_packages/";
pub const FROM_PACKAGE: &str = "../../../";
/// How many folders are around a package in [`PACKAGES`], with its own: the host, the owner, and the name with the version.
pub const DEPTH: usize = 3;
/// In the folder for a package, has what `neoc.lock` said about it when it was installed: see [`write_record`].
pub const RECORD: &str = ".installed";

/// The path to the folder for a package, from the folder of all packages.
fn path_from_packages(release: &Release) -> String {
    format!("github.com/{release}")
}

/// The folder for a package, from the project. In it are the aliases of the package, in a `.luaurc`, and next to that the
/// folder with its files: Luau looks for the aliases of an `init.luau` only outside of the folder that this is in.
pub fn folder_from_project(release: &Release) -> PathBuf {
    Path::new(PACKAGES).join(path_from_packages(release))
}

/// The folder with the files, in the folder for the package.
pub fn files_in(folder: &Path, release: &Release) -> PathBuf {
    folder.join(name_of_files(release))
}

fn name_of_files(release: &Release) -> &str {
    release.repository.name()
}

pub fn library_in(folder: &Path, release: &Release) -> PathBuf {
    files_in(folder, release).join(library())
}

/// Says what is in the folder for a package, once everything is.
pub fn write_record(folder: &Path, package: &Package) -> io::Result<()> {
    fs::write(folder.join(RECORD), record_of(package))
}

/// All that `neoc.lock` says about the package, which was compared with the package itself. So a package is installed again
/// whenever something about it is not the same any more.
pub fn record_of(package: &Package) -> String {
    let mut record = package.record();
    if !package.native.is_empty() {
        record += &format!("# On {}\n", system::THIS);
    }
    record
}

/// The aliases for what a project or a package names, without names that are taken already. `to_packages` leads from
/// there to the folder of all packages.
pub fn aliases_for(dependencies: &Dependencies, packages: &Packages, to_packages: &str) -> Aliases {
    let alias = |(name, wanted): (&String, &Release)| {
        // The lock file has a package for everything that anyone names.
        let package = &packages[&wanted.release_line()];
        let release = &package.release;
        let path = format!(
            "{to_packages}{}/{}{}",
            path_from_packages(release),
            name_of_files(release),
            if package.starts_in_src { "/src" } else { "" }
        );
        (name.clone(), path)
    };
    let free = dependencies.iter().filter(|(name, _)| !is_taken(name));
    free.map(alias).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_lead_to_the_folder_of_all_packages() {
        assert_eq!(FROM_PROJECT, format!("./{PACKAGES}/"));
        assert_eq!(FROM_PACKAGE, "../".repeat(DEPTH));
        let release = "example/pears@v1.0.0".parse().unwrap();
        assert_eq!(path_from_packages(&release).split('/').count(), DEPTH);
    }
}
