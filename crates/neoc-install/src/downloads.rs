use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

use tempfile::{NamedTempFile, TempPath};

use crate::{
    Error,
    aliases::{self, Aliases},
    archive::Files,
    checksum,
    github::GitHub,
    lock::{self, Package},
    manifest::{self, Manifest},
    project::{FROM_PROJECT, files_in, in_file, library_in, write_record},
    release::Release,
    system,
};

/// The file in a release with the checksums of its native modules, as `sha256sum` prints them.
const CHECKSUMS: &str = "SHA256SUMS";

/// Gets releases, and keeps those that it had to look into until they are written.
pub struct Downloads {
    github: GitHub,
    /// Of what was described, until it is written. Not in memory, which many packages could fill.
    archives: BTreeMap<Release, TempPath>,
}

impl Downloads {
    pub fn new(github: GitHub) -> Self {
        Self {
            github,
            archives: BTreeMap::new(),
        }
    }

    /// Finds out about a release that nobody has locked yet.
    pub fn describe(&mut self, release: &Release) -> Result<Package, Error> {
        let archive = self.github.archive(release)?;
        let files = unpack(release, &archive[..])?;
        self.archives
            .insert(release.clone(), keep_for_later(&archive)?);
        let manifest = manifest_of(release, &files)?;
        let checksum = files.checksum();
        let native = if manifest.systems.is_empty() {
            BTreeMap::new()
        } else {
            self.native_checksums(release, &manifest.systems)?
        };
        Ok(Package {
            release: release.clone(),
            checksum,
            dependencies: manifest.dependencies,
            native,
        })
    }

    /// For every system, so that the lock file is good for all of them.
    fn native_checksums(
        &self,
        release: &Release,
        systems: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, String>, Error> {
        let list = self.github.asset(release, CHECKSUMS)?;
        let list = String::from_utf8_lossy(&list);
        let of_system = |system: &String| {
            let asset = system::asset(system);
            let checksum = checksum::find(&list, &asset);
            let checksum = checksum.ok_or_else(|| {
                format!("{CHECKSUMS} of `{release}` has no checksum for `{asset}`")
            })?;
            Ok((system.clone(), checksum))
        };
        systems.iter().map(of_system).collect()
    }

    /// Writes a package into this folder, with the native module for this system.
    pub fn write(&mut self, package: &Package, folder: &Path) -> Result<(), Error> {
        let release = &package.release;
        let library = self.library(package)?;
        let files = match self.archives.remove(release) {
            Some(archive) => {
                let file = File::open(&archive).map_err(|error| in_file(&archive, &error))?;
                unpack(release, file)?
            }
            None => unpack(release, &self.github.archive(release)?[..])?,
        };
        verify_checksum(&files.checksum(), &package.checksum, &release.to_string())?;
        let manifest = manifest_of(release, &files)?;
        if manifest.dependencies != package.dependencies
            || !manifest.systems.iter().eq(package.native.keys())
        {
            return Err(format!(
                "{} does not have what `{release}` needs. {}",
                lock::FILE,
                lock::REPAIR
            ));
        }

        let in_folder = |error| in_file(folder, &error);
        let place = files_in(folder, release);
        files.write(&place).map_err(in_folder)?;
        hide_aliases_of_author(&files, &place).map_err(in_folder)?;
        if let Some(library) = library {
            fs::write(library_in(folder, release), library).map_err(in_folder)?;
        }
        write_record(folder, package).map_err(in_folder)?;
        Ok(())
    }

    fn library(&self, package: &Package) -> Result<Option<Vec<u8>>, Error> {
        let release = &package.release;
        if package.native.is_empty() {
            return Ok(None);
        }
        let Some(checksum) = package.native.get(system::THIS) else {
            let systems: Vec<_> = package.native.keys().map(String::as_str).collect();
            return Err(format!(
                "`{release}` has no native module for {}, only for {}",
                system::THIS,
                systems.join(", ")
            ));
        };
        let asset = system::asset(system::THIS);
        let library = self.github.asset(release, &asset)?;
        verify_checksum(
            &checksum::of(&library),
            checksum,
            &format!("{asset} of {release}"),
        )?;
        Ok(Some(library))
    }
}

fn unpack(release: &Release, archive: impl Read) -> Result<Files, Error> {
    Files::unpack(archive).map_err(|error| format!("`{release}`: {error}"))
}

/// `Err` also if the files are not those of a package.
fn manifest_of(release: &Release, files: &Files) -> Result<Manifest, Error> {
    let text = |path| {
        let text = files.text(path);
        text.map_err(|error| format!("{release}/{error}"))
    };
    if text("init.luau")?.or(text("init.lua")?).is_none() {
        return Err(format!(
            "`{release}` is not a package: it has no `init.luau`"
        ));
    }
    // Not `join`: this is no path of this system, and looks the same on all of them.
    let origin = format!("{release}/{}", manifest::FILE);
    let manifest = Manifest::parse(
        text(manifest::FILE)?.unwrap_or_default(),
        Path::new(&origin),
    )?;
    if !manifest.systems.is_empty() && text(system::TYPES)?.is_none() {
        return Err(format!(
            "`{release}` has native modules, but no `{}` with their types",
            system::TYPES
        ));
    }
    Ok(manifest)
}

/// Writes a file that goes away with the result. It is not open, because a system has a limit for those.
fn keep_for_later(archive: &[u8]) -> Result<TempPath, Error> {
    let keep = || {
        let mut file = NamedTempFile::new()?;
        file.write_all(archive)?;
        Ok(file.into_temp_path())
    };
    keep().map_err(|error: io::Error| format!("a temporary file: {error}"))
}

/// The author of a package installs what it uses in the same way. Those aliases lead to folders that are not here, and
/// would hide the ones that neoc writes for the package. A broken file stays, and Luau says so when it needs it.
fn hide_aliases_of_author(files: &Files, folder: &Path) -> io::Result<()> {
    for (path, text) in files.named(aliases::FILE) {
        if let Ok(text) = aliases::replace(text, FROM_PROJECT, &Aliases::new()) {
            fs::write(folder.join(path), text)?;
        }
    }
    Ok(())
}

fn verify_checksum(found: &str, expected: &str, name: &str) -> Result<(), Error> {
    if found == expected {
        return Ok(());
    }
    Err(format!(
        "{name} is not what it should be: its checksum is {found}, not {expected}. Somebody changed the release after it was published, or the download is broken"
    ))
}
