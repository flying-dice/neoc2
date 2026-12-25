use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

use neoc_module::files::TYPES;
use semver::Version;
use tempfile::{NamedTempFile, TempPath};

use crate::{
    Error,
    aliases::{Aliases, ConfigurationFile},
    archive::Files,
    checksum,
    github::GitHub,
    layout::{FROM_PROJECT, files_in, library_in, write_record},
    lock::{self, Package},
    luau_data,
    manifest::{self, Manifest},
    names,
    project::in_file,
    release::{Release, Repository},
    system,
};

/// The file in a release with the checksums of its native modules, as `sha256sum` prints them.
const CHECKSUMS: &str = "SHA256SUMS";

/// For the names in one package. Nobody reads more, and a package can have a million.
const MOST_WARNINGS: usize = 20;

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
        let Contents { files, manifest } = self.look_into(release)?;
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

    /// What the package calls itself. `locked` is what is known about this release already.
    pub fn name(
        &mut self,
        release: &Release,
        locked: Option<&Package>,
    ) -> Result<Option<String>, Error> {
        let contents = self.look_into(release)?;
        if let Some(locked) = locked {
            contents.check_unchanged(locked)?;
        }
        Ok(contents.manifest.name)
    }

    /// Keeps the archive, because it will be needed again.
    fn look_into(&mut self, release: &Release) -> Result<Contents, Error> {
        if let Some(archive) = self.archives.get(release) {
            return Contents::in_file(release, archive);
        }
        let archive = self.github.archive(release)?;
        let contents = Contents::unpack(release, &archive[..])?;
        self.archives
            .insert(release.clone(), keep_for_later(&archive)?);
        Ok(contents)
    }

    /// Drops the archive that [`Self::look_into`] has kept. Downloads one if there is none.
    fn take(&mut self, release: &Release) -> Result<Contents, Error> {
        match self.archives.remove(release) {
            Some(archive) => Contents::in_file(release, &archive),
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

    /// Writes a package into this folder, with the native module for this system. Returns warnings.
    pub fn write(&mut self, package: &Package, folder: &Path) -> Result<Vec<String>, Error> {
        let release = &package.release;
        let library = self.library(package)?;
        let contents = self.take(release)?;
        contents.check_unchanged(package)?;
        let Contents { files, manifest } = contents;
        if manifest.dependencies != package.dependencies
            || starts_in_src(&files) != package.starts_in_src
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
        let configurations = configurations_without_aliases_of_author(&files);
        for Configuration { path, text, .. } in &configurations {
            fs::write(place.join(path), &**text).map_err(in_folder)?;
        }
        if let Some(library) = library {
            fs::write(library_in(folder, release), library).map_err(in_folder)?;
        }
        write_record(folder, package).map_err(in_folder)?;
        Ok(warnings_for_names(package, &files, &configurations))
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
    fn in_file(release: &Release, archive: &Path) -> Result<Self, Error> {
        let file = File::open(archive).map_err(|error| in_file(archive, &error))?;
        Self::unpack(release, file)
    }

    fn unpack(release: &Release, archive: impl Read) -> Result<Self, Error> {
        let files = Files::unpack(archive).map_err(|error| format!("`{release}`: {error}"))?;
        // It can be of use without an `init.luau`: scripts can load its files one by one.
        if !files.has_luau() {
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
        return Ok(Manifest::new(release.repository.name()));
    };
    // Not `join`: this is no path of this system, and looks the same on all of them.
    let origin = format!("{release}/{}", manifest::FILE);
    let manifest = Manifest::parse(manifest, Path::new(&origin))?;
    if !manifest.systems.is_empty() && text(TYPES)?.is_none() {
        return Err(format!(
            "`{release}` has native modules, but no `{}` with their types",
            TYPES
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

/// A file with aliases, as a package gets installed with it.
struct Configuration<'a> {
    path: &'a str,
    file: ConfigurationFile,
    text: Cow<'a, str>,
}

/// The author of a package installs what it uses in the same way. Those aliases lead to folders that are not here, and
/// would hide the ones that neoc writes for the package, so they are left out. A broken file stays, and
/// Luau says so when it needs it. One that computes its aliases stays too, and Luau takes those before the ones of neoc.
fn configurations_without_aliases_of_author(files: &Files) -> Vec<Configuration<'_>> {
    let mut configurations = Vec::new();
    for file in ConfigurationFile::ALL {
        for (path, text) in files.named(file.name()) {
            // The author's packages are at the top of the repository, or next to this file.
            let to_top = "../".repeat(path.matches('/').count());
            let at_top = format!("{to_top}{FROM_PROJECT}");
            let without = |text: &str, packages| file.replace(text, packages, &Aliases::new());
            let changed = without(text, &at_top).and_then(|text| without(&text, FROM_PROJECT));
            configurations.push(Configuration {
                path,
                file,
                text: changed.map_or(text.into(), Cow::Owned),
            });
        }
    }
    configurations
}

/// A line for each name that a file of the package loads and that nothing explains. It is no error: whoever installs a package
/// cannot repair it, and may never need that file, such as a test.
fn warnings_for_names(
    package: &Package,
    files: &Files,
    configurations: &[Configuration<'_>],
) -> Vec<String> {
    let lower_case = |name: &String| name.to_ascii_lowercase();
    let declared: BTreeSet<_> = package.dependencies.keys().map(lower_case).collect();
    let aliases: Vec<_> = configurations
        .iter()
        .map(|configuration| {
            let folder = Path::new(configuration.path).parent();
            let names = configuration.file.names(&configuration.text);
            let names = names.map(|names| names.iter().map(lower_case).collect::<BTreeSet<_>>());
            (folder, names)
        })
        .collect();
    let mut unknown = BTreeSet::new();
    let mut warnings = Vec::new();
    for (path, text) in files.scripts() {
        let folders = folders_with_aliases_for(path);
        let aliases = aliases.iter();
        let aliases = aliases.filter(|(folder, _)| folders.contains(folder));
        let Ok(aliases) = aliases
            .map(|(_, names)| names.as_ref())
            .collect::<Result<Vec<_>, _>>()
        else {
            // Whatever a file computes, Luau finds.
            continue;
        };
        for name in luau_data::required_names(text) {
            let key = lower_case(&name);
            let is_known = names::is_taken(&name)
                || declared.contains(&key)
                || aliases.iter().any(|names| names.contains(&key));
            if !is_known && unknown.insert(key) && unknown.len() <= MOST_WARNINGS {
                warnings.push(format!(
                    "warning: {path} of `{}` loads `@{name}`, but the package does not say what that is, so it will not be found",
                    package.release
                ));
            }
        }
    }
    if unknown.len() > MOST_WARNINGS {
        warnings.push(format!(
            "warning: `{}` loads {} more names that it does not explain",
            package.release,
            unknown.len() - MOST_WARNINGS
        ));
    }
    warnings
}

/// The folders in a package where Luau looks for the aliases of this file.
fn folders_with_aliases_for(script: &str) -> Vec<Option<&Path>> {
    let script = Path::new(script);
    let is_init = script.file_stem().is_some_and(|stem| stem == "init");
    // An `init.luau` is the module of its folder, so Luau starts around that.
    let folders = script.ancestors().skip(if is_init { 2 } else { 1 });
    folders.map(Some).collect()
}

fn verify_checksum(found: &str, expected: &str, name: &str) -> Result<(), Error> {
    if found == expected {
        return Ok(());
    }
    Err(format!(
        "{name} is not what it should be: its checksum is {found}, not {expected}. Somebody changed the release after it was published, or the download is broken"
    ))
}
