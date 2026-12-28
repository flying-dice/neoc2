use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

use neoc_module::files as native_files;
use semver::Version;
use tempfile::{NamedTempFile, TempPath};

use crate::{
    Error,
    archive::Files,
    checksum,
    disk::in_file,
    github::GitHub,
    layout::{files_in, library_in, write_record},
    lock::{self, Package},
    manifest::{self, Manifest},
    package_aliases::{
        Configuration, configurations_without_aliases_of_author, warnings_for_names,
    },
    release::{Release, Repository},
    requested_modules::line_for_requested_modules,
    system,
};

/// The file in a release with the checksums of its native modules, as `sha256sum` prints them.
const CHECKSUMS: &str = "SHA256SUMS";

/// Gets releases, and keeps each until it is written.
pub struct Downloads {
    github: GitHub,
    /// Not in memory, which many packages could fill.
    archives: BTreeMap<Release, TempPath>,
}

impl Downloads {
    pub fn new(github: GitHub) -> Self {
        Self {
            github,
            archives: BTreeMap::new(),
        }
    }

    pub fn latest(&self, repository: &Repository) -> Result<Version, Error> {
        self.github.latest(repository)
    }

    /// Finds out about a release that nobody has locked yet.
    pub fn describe(&mut self, release: &Release) -> Result<Package, Error> {
        let Contents { files, manifest } = self.unpack_and_keep(release)?;
        let checksum = files.checksum();
        let native = if manifest.systems.is_empty() {
            BTreeMap::new()
        } else {
            self.native_checksums(release, &manifest.systems)?
        };
        Ok(Package {
            release: release.clone(),
            checksum,
            starts_in_src: starts_in_src(&files),
            dependencies: manifest.dependencies,
            native,
        })
    }

    /// What the package calls itself. Downloads it for that, unless it is there. `Err` if it is not as it was locked: `locked` is what is known about this release already.
    pub fn fetch_own_name(
        &mut self,
        release: &Release,
        locked: Option<&Package>,
    ) -> Result<Option<String>, Error> {
        let contents = self.unpack_and_keep(release)?;
        if let Some(locked) = locked {
            contents.check_unchanged(locked)?;
        }
        Ok(contents.manifest.name)
    }

    /// Keeps the archive, because it will be needed again.
    fn unpack_and_keep(&mut self, release: &Release) -> Result<Contents, Error> {
        if let Some(archive) = self.archives.get(release) {
            return Contents::unpack_file(release, archive);
        }
        let archive = self.github.archive(release)?;
        let contents = Contents::unpack(release, &archive[..])?;
        self.archives
            .insert(release.clone(), keep_for_later(&archive)?);
        Ok(contents)
    }

    /// Drops the archive that [`Self::unpack_and_keep`] has kept. Downloads one if there is none.
    fn unpack_and_drop(&mut self, release: &Release) -> Result<Contents, Error> {
        match self.archives.remove(release) {
            Some(archive) => Contents::unpack_file(release, &archive),
            None => Contents::unpack(release, &self.github.archive(release)?[..]),
        }
    }

    /// For every system, so that the lock file is good for all of them.
    fn native_checksums(
        &self,
        release: &Release,
        systems: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, String>, Error> {
        let list = self.github.asset(release, CHECKSUMS)?;
        let list = String::from_utf8_lossy(&list);
        let checksums = checksum::parse_list(&list);
        let of_system = |system: &String| {
            let asset = system::asset(system);
            let checksum = checksums.get(&*asset).ok_or_else(|| {
                format!("{CHECKSUMS} of `{release}` has no checksum for `{asset}`")
            })?;
            Ok((system.clone(), checksum.clone()))
        };
        systems.iter().map(of_system).collect()
    }

    /// Writes a package into this folder, with the native module for this system. Returns what to tell the user about it.
    pub fn write(&mut self, package: &Package, folder: &Path) -> Result<Vec<String>, Error> {
        let release = &package.release;
        let library = self.library(package)?;
        let contents = self.unpack_and_drop(release)?;
        contents.check_unchanged(package)?;
        contents.check_needs(package)?;
        let files = contents.files;

        let in_folder = |error| in_file(folder, &error);
        let place = files_in(folder, release);
        files.write(&place).map_err(in_folder)?;
        let configurations = configurations_without_aliases_of_author(&files);
        for Configuration { path, text, .. } in &configurations {
            fs::write(place.join(path), &**text).map_err(in_folder)?;
        }
        if let Some(library) = library {
            // Never in the place of a file of the package, which can have this name in upper case.
            let path = library_in(folder, release);
            let file = File::create_new(&path).and_then(|mut file| file.write_all(&library));
            file.map_err(|error| in_file(&path, &error))?;
        }
        write_record(folder, package).map_err(in_folder)?;
        let mut lines = warnings_for_names(package, &files, &configurations);
        lines.extend(line_for_requested_modules(release, &files));
        Ok(lines)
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

/// What is in the archive of a release. Whoever has one knows that it is a package.
struct Contents {
    files: Files,
    /// An empty one if the package has none.
    manifest: Manifest,
}

impl Contents {
    fn unpack_file(release: &Release, archive: &Path) -> Result<Self, Error> {
        let file = File::open(archive).map_err(|error| in_file(archive, &error))?;
        Self::unpack(release, file)
    }

    fn unpack(release: &Release, archive: impl Read) -> Result<Self, Error> {
        let files = Files::unpack(archive).map_err(|error| format!("`{release}`: {error}"))?;
        // It can be of use without an `init.luau`: scripts can load its files one by one.
        if !files.has_scripts() {
            return Err(format!(
                "`{release}` is not a package: it has no file of Luau"
            ));
        }
        let manifest = manifest_of(release, &files)?;
        Ok(Self { files, manifest })
    }

    fn check_unchanged(&self, locked: &Package) -> Result<(), Error> {
        let name = locked.release.to_string();
        verify_checksum(&self.files.checksum(), &locked.checksum, &name)
    }

    /// Whether the lock file says the same as the files about what the package needs. Somebody can have edited it.
    fn check_needs(&self, locked: &Package) -> Result<(), Error> {
        let Self { files, manifest } = self;
        if manifest.dependencies == locked.dependencies
            && starts_in_src(files) == locked.starts_in_src
            && manifest.systems.iter().eq(locked.native.keys())
        {
            return Ok(());
        }
        Err(format!(
            "{} does not have what `{}` needs. {}",
            lock::FILE,
            locked.release,
            lock::REPAIR
        ))
    }
}

/// As in Lute, a package can start in its folder `src`.
fn starts_in_src(files: &Files) -> bool {
    let starts_in = |folder: &str| {
        let mut names = ["init.luau", "init.lua"].iter();
        names.any(|name| files.has(&format!("{folder}{name}")))
    };
    !starts_in("") && starts_in("src/")
}

/// An empty one if the package has none.
fn manifest_of(release: &Release, files: &Files) -> Result<Manifest, Error> {
    let text = |file| {
        let text = files.text(file);
        text.map_err(|error| format!("{release}/{error}"))
    };
    let Some(manifest) = text(manifest::FILE)? else {
        let mut manifest = Manifest::new(release.repository.name());
        manifest.name = None;
        return Ok(manifest);
    };
    // Not `join`: this is no path of this system, and looks the same on all of them.
    let origin = format!("{release}/{}", manifest::FILE);
    let manifest = Manifest::parse(manifest, Path::new(&origin))?;
    if !manifest.systems.is_empty() && text(native_files::TYPES)?.is_none() {
        return Err(format!(
            "`{release}` has native modules, but no `{}` with their types",
            native_files::TYPES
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

fn verify_checksum(found: &str, expected: &str, name: &str) -> Result<(), Error> {
    if found == expected {
        return Ok(());
    }
    Err(format!(
        "{name} is not what it should be: its checksum is {found}, not {expected}. Somebody changed the release after it was published, or the download is broken"
    ))
}
