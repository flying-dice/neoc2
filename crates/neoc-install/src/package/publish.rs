//! Writes one version of a package into a folder of its own, as `neoc install` takes it.

use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use native_release::asset;

use super::{
    Host,
    check::{Checked, archive_name},
    on_github, say,
};
use crate::{
    Error, checksum,
    disk::in_file,
    downloads::CHECKSUMS,
    release::{Release, Repository},
};

pub fn run(
    package: &Path,
    assets: Option<&Path>,
    output: &Path,
    github: Option<&Repository>,
    host: &Host,
) -> Result<(), Error> {
    let checked = Checked::read(package, host)?;
    checked.expect_outside(output, "--output")?;
    let folder = output.join(format!("{}-{}", checked.name, checked.version));
    // Whoever has locked a version gets an error once it is another one.
    if folder.symlink_metadata().is_ok() {
        return Err(format!(
            "{} is there already, and a version never changes. Write another `version` into loom.config.luau",
            folder.display()
        ));
    }
    let release = github.map(|repository| Release {
        repository: repository.clone(),
        version: checked.version.clone(),
    });
    let files = release_files(&checked, assets)?;
    if let Some(release) = &release {
        on_github::check_tag(release, &checked)?;
    }
    checked.tell_notes();
    write(output, &folder, &files)?;
    say(&format!(
        "published {} in {}",
        checked.title(),
        folder.display()
    ));
    let archive = for_install(&folder.join(archive_name(&checked.name)));
    say(&format!(
        "install it with: neoc install {}",
        archive.display()
    ));
    if let Some(release) = &release {
        let paths: Vec<_> = files.iter().map(|(name, _)| folder.join(name)).collect();
        on_github::create(release, &paths).map_err(|error| {
            format!(
                "{error}. Only {} is written. Delete it before you try again",
                folder.display()
            )
        })?;
        say(&format!("released {release} on GitHub"));
    }
    Ok(())
}

/// The names and contents of all files of the version: the archive, a library for each system, and their checksums.
fn release_files(
    checked: &Checked,
    assets: Option<&Path>,
) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut files = vec![(archive_name(&checked.name), checked.archive.clone())];
    if let Some(verified) = checked.verify(&checked.assets(assets)?, false)? {
        let names = verified.records.iter().map(|record| asset(&record.system));
        files.extend(names.zip(verified.libraries));
    }
    let sums = files
        .iter()
        .map(|(name, content)| format!("{}  {name}\n", checksum::of(content)));
    let sums: String = sums.collect();
    files.push((CHECKSUMS.to_owned(), sums.into_bytes()));
    Ok(files)
}

/// Into a folder beside it first, so that nobody finds half of a version.
fn write(output: &Path, folder: &Path, files: &[(String, Vec<u8>)]) -> Result<(), Error> {
    fs::create_dir_all(output).map_err(|error| in_file(output, &error))?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".neoc-package-");
    // As any other folder of the user: others may read what is published.
    #[cfg(unix)]
    builder.permissions(PermissionsExt::from_mode(0o777));
    let temporary = builder.tempdir_in(output);
    let temporary = temporary.map_err(|error| in_file(output, &error))?;
    for (name, content) in files {
        let path = temporary.path().join(name);
        fs::write(&path, content).map_err(|error| in_file(&path, &error))?;
    }
    fs::rename(temporary.path(), folder).map_err(|error| in_file(folder, &error))
}

/// `neoc install` takes `out/pears.tar.gz` for a repository on GitHub, and `./out/pears.tar.gz` for a file.
fn for_install(path: &Path) -> PathBuf {
    if path.is_absolute() || path.starts_with(".") || path.starts_with("..") {
        path.to_owned()
    } else {
        Path::new(".").join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_to_install_is_a_path() {
        for (path, expected) in [
            ("out/pears.tar.gz", "./out/pears.tar.gz"),
            ("./out/pears.tar.gz", "./out/pears.tar.gz"),
            ("../out/pears.tar.gz", "../out/pears.tar.gz"),
        ] {
            assert_eq!(for_install(Path::new(path)), Path::new(expected));
        }
    }
}
