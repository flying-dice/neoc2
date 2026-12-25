use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use tempfile::TempDir;

use crate::{
    Error,
    aliases::ConfigurationFile,
    changes::Changes,
    downloads::Downloads,
    github::GitHub,
    layout::{FROM_PACKAGE, FROM_PROJECT, PACKAGES, aliases_for, folder_from_project},
    lock::{self, Lock, Package, Packages},
    manifest::{self, Manifest},
    names::{self, Dependencies},
    project::{Project, check_readable, in_file},
    release::{Release, ReleaseLine, Repository, parse_version},
    select::select,
};

const IGNORE_ALL: &str = "# Written by `neoc install`, which gets all of this again.\n*\n";

/// What `neoc install` is asked to do.
pub enum Request {
    /// Install what the manifest names.
    All,
    /// The same, but fail if `neoc.lock` does not fit it, instead of changing that.
    Locked,
    /// Add this package, or change its version: `example/pears`, or `example/pears@v1.2.0`.
    Package(String),
}

/// Installs into the project around the current directory, completely or not at all. Old packages
/// that cannot be removed are only a warning. Returns lines that say
/// what was installed and removed, or that nothing was.
pub fn install(request: &Request) -> Result<Vec<String>, Error> {
    let project = Project::find()?;
    let github = GitHub::new()?;
    let before = UserFiles::read(&project)?;
    let mut manifest = before.manifest(&project)?;
    let old_lock = before.lock(&project)?;
    let mut downloads = Downloads::new(github);
    if let Request::Package(wanted) = request {
        add(&mut manifest, wanted, &old_lock, &mut downloads)?;
    }
    let lock_fits = old_lock.dependencies == manifest.dependencies;
    // An error here is a warning later, where old packages are removed.
    let nothing_is_installed = || {
        project
            .installed()
            .is_ok_and(|installed| installed.is_empty())
    };
    let has_no_packages = lock_fits && manifest.dependencies.is_empty() && nothing_is_installed();
    if has_no_packages
        && updated_settings(&project, &before.settings, &old_lock)? == before.settings.text
    {
        return Ok(vec!["nothing to install".to_owned()]);
    }
    if !lock_fits && matches!(request, Request::Locked) {
        return Err(format!(
            "{} does not fit {}. Run `neoc install` and commit both",
            lock::FILE,
            manifest::FILE
        ));
    }
    let lock = if lock_fits {
        old_lock
    } else {
        choose_again(&old_lock, &manifest, &mut downloads)?
    };
    let missing = missing_packages(&project, &lock.packages);

    // Nothing in the project changes before all of it is ready.
    let mut prepared = Prepared::new(&project)?;
    let mut report = prepare_packages(&missing, &lock.packages, &mut downloads, &mut prepared)?;
    prepare_files(&project, &before, &lock, &mut prepared)?;
    if matches!(request, Request::Package(_)) {
        prepared.add_file(Path::new(manifest::FILE), manifest.text())?;
    }
    if !lock_fits {
        report.extend(warnings_for_native_code(&lock));
        prepared.add_file(Path::new(lock::FILE), &lock.text())?;
    }
    report.extend(change_project(
        &project,
        &before,
        &lock.packages,
        &missing,
        prepared,
    )?);
    if report.is_empty() {
        report.push("everything is installed".to_owned());
    }
    Ok(report)
}

/// Puts everything into its place, unless the project is not as it was `before`. Returns a line for each package that was
/// removed.
fn change_project(
    project: &Project,
    before: &UserFiles,
    packages: &Packages,
    missing: &BTreeSet<&Release>,
    prepared: Prepared,
) -> Result<Vec<String>, Error> {
    // Others change the project only before this, which the next line notices, or after all of the changes here.
    let _exclusive_access = project.wait_for_exclusive_access()?;
    if UserFiles::read(project)? != *before || missing_packages(project, packages) != *missing {
        return Err("the project was changed in the meantime. Run `neoc install` again".to_owned());
    }
    let Prepared { temporary, moves } = prepared;
    let mut changes = Changes::new(project, temporary, before.contents())?;
    for (new, place) in &moves {
        changes.put(new, place)?;
    }
    let report = remove_unneeded(project, packages, &mut changes);
    // Fails if somebody has made the other file with aliases since: Luau does not take both.
    Settings::read(project)?;
    changes.keep();
    Ok(report)
}

fn missing_packages<'a>(project: &Project, packages: &'a Packages) -> BTreeSet<&'a Release> {
    let missing = packages
        .values()
        .filter(|package| !project.has_matching_record(package));
    missing.map(|package| &package.release).collect()
}

/// What everything is prepared from. It is read again and compared before the project changes, because these files are
/// read one after the other, and somebody can change them in the meantime.
#[derive(PartialEq)]
struct UserFiles {
    manifest: Option<String>,
    lock: Option<String>,
    settings: Settings,
}

/// The file with the aliases of the project, or the one to get them.
#[derive(PartialEq)]
struct Settings {
    file: ConfigurationFile,
    text: Option<String>,
}

impl Settings {
    fn read(project: &Project) -> Result<Self, Error> {
        let text = project.read(ConfigurationFile::Json.name())?;
        let luau_text = project.read(ConfigurationFile::Luau.name())?;
        let (file, text) = match (text, luau_text) {
            (Some(_), Some(_)) => {
                return Err(format!(
                    "{}: there is a {} too, and Luau does not take both",
                    project.path(ConfigurationFile::Luau.name()).display(),
                    ConfigurationFile::Json.name()
                ));
            }
            (None, Some(text)) => (ConfigurationFile::Luau, Some(text)),
            (text, None) => (ConfigurationFile::Json, text),
        };
        Ok(Self { file, text })
    }
}

impl UserFiles {
    fn read(project: &Project) -> Result<Self, Error> {
        Ok(Self {
            manifest: project.read(manifest::FILE)?,
            lock: project.read(lock::FILE)?,
            settings: Settings::read(project)?,
        })
    }

    /// By their places in the project.
    fn contents(&self) -> [(&'static str, Option<&str>); 3] {
        [
            (manifest::FILE, self.manifest.as_deref()),
            (lock::FILE, self.lock.as_deref()),
            (self.settings.file.name(), self.settings.text.as_deref()),
        ]
    }

    fn manifest(&self, project: &Project) -> Result<Manifest, Error> {
        let text = self.manifest.as_deref();
        text.map_or_else(
            || Ok(Manifest::new(project.name())),
            |text| Manifest::parse(text, &project.path(manifest::FILE)),
        )
    }

    fn lock(&self, project: &Project) -> Result<Lock, Error> {
        let text = self.lock.as_deref();
        text.map_or_else(
            || Ok(Lock::default()),
            |text| Lock::parse(text, &project.path(lock::FILE)),
        )
    }
}

/// Names a package in the manifest.
fn add(
    manifest: &mut Manifest,
    wanted: &str,
    lock: &Lock,
    downloads: &mut Downloads,
) -> Result<(), Error> {
    let (repository, version) = match wanted.split_once('@') {
        Some((repository, version)) => (repository, Some(parse_version(version)?)),
        None => (wanted, None),
    };
    let repository: Repository = repository.parse()?;
    let known = known_name(&repository, &manifest.dependencies)?;
    let version = match version {
        Some(version) => version,
        None => downloads.latest(&repository)?,
    };
    let release = Release {
        repository,
        version,
    };
    let name = match known {
        Some(name) => name,
        None => new_name(&release, &manifest.dependencies, lock, downloads)?,
    };
    manifest.set_dependency(&name, &release)
}

/// The name that a repository has in the manifest.
fn known_name(
    repository: &Repository,
    dependencies: &Dependencies,
) -> Result<Option<String>, Error> {
    let known: Vec<_> = dependencies
        .iter()
        .filter(|(_, release)| release.repository == *repository)
        .map(|(name, _)| name.as_str())
        .collect();
    match known.as_slice() {
        [] => Ok(None),
        [name] => Ok(Some((*name).to_owned())),
        several => {
            let names = several.join("` and `");
            Err(format!(
                "{} names `{repository}` as `{names}`. Change the version there",
                manifest::FILE
            ))
        }
    }
}

/// What the package calls itself, or else its repository.
fn new_name(
    release: &Release,
    dependencies: &Dependencies,
    lock: &Lock,
    downloads: &mut Downloads,
) -> Result<String, Error> {
    let own_name = downloads.name(release, lock.locked(release))?;
    let name = match own_name.filter(|name| names::check_free(name).is_ok()) {
        Some(name) => name,
        None => {
            let name = release.repository.name();
            names::check_free(name)?;
            name.to_owned()
        }
    };
    if let Some((_, other)) = dependencies
        .iter()
        .find(|(other, _)| other.eq_ignore_ascii_case(&name))
    {
        return Err(format!(
            "`{name}` is already the name of `{other}`. Give one of them another name in {}",
            manifest::FILE
        ));
    }
    Ok(name)
}

/// Versions that were locked keep their checksums, so nobody can change one unnoticed.
fn choose_again(old: &Lock, manifest: &Manifest, downloads: &mut Downloads) -> Result<Lock, Error> {
    let packages = select(&manifest.dependencies, |release| {
        old.locked(release).map_or_else(
            || downloads.describe(release),
            |package| Ok(package.clone()),
        )
    })?;
    Ok(Lock {
        dependencies: manifest.dependencies.clone(),
        packages,
    })
}

/// A line for each package with native code that is there in several versions. Two of a library in one process can get in each
/// other's way, unlike two of a file of Luau.
fn warnings_for_native_code(lock: &Lock) -> Vec<String> {
    let mut versions: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (line, package) in &lock.packages {
        if !package.native.is_empty() {
            let repository = &package.release.repository;
            versions
                .entry(repository)
                .or_default()
                .push((line, package));
        }
    }
    let several = versions.values().filter(|versions| versions.len() > 1);
    let warning = |versions: &Vec<(&ReleaseLine, &Package)>| {
        let versions = versions.iter().map(|(line, package)| {
            let users = users_of(line, lock).join(" and ");
            format!("`{}` for {users}", package.release)
        });
        let versions: Vec<_> = versions.collect();
        format!(
            "warning: one script can load several versions of the same native code: {}",
            versions.join(", ")
        )
    };
    several.map(warning).collect()
}

/// Who names a version from this line.
fn users_of(line: &ReleaseLine, lock: &Lock) -> Vec<String> {
    let names_it = |dependencies: &Dependencies| {
        let mut releases = dependencies.values();
        releases.any(|release| release.release_line() == *line)
    };
    let project = names_it(&lock.dependencies).then(|| "this project".to_owned());
    let packages = lock.packages.values();
    let packages = packages.filter(|package| names_it(&package.dependencies));
    let packages = packages.map(|package| format!("`{}`", package.release));
    project.into_iter().chain(packages).collect()
}

/// Prepares the packages that are missing, and new aliases for the others. Returns a line for each that was missing, and
/// warnings.
fn prepare_packages(
    missing: &BTreeSet<&Release>,
    packages: &Packages,
    downloads: &mut Downloads,
    prepared: &mut Prepared,
) -> Result<Vec<String>, Error> {
    let mut report = Vec::new();
    for package in packages.values() {
        let place = folder_from_project(&package.release);
        let aliases = package_aliases(package, packages)?;
        if !missing.contains(&package.release) {
            // Its dependencies can have other versions now.
            prepared.add_file(&place.join(ConfigurationFile::Json.name()), &aliases)?;
            continue;
        }
        let folder = prepared.add_folder(&place)?;
        write_file(&folder.join(ConfigurationFile::Json.name()), &aliases)?;
        let warnings = downloads.write(package, &folder)?;
        report.push(installed_line(package));
        report.extend(warnings);
    }
    Ok(report)
}

/// Prepares what makes the packages known to Luau, and unknown to Git.
fn prepare_files(
    project: &Project,
    before: &UserFiles,
    lock: &Lock,
    prepared: &mut Prepared,
) -> Result<(), Error> {
    prepared.add_file(&Path::new(PACKAGES).join(".gitignore"), IGNORE_ALL)?;
    if let Some(settings) = updated_settings(project, &before.settings, lock)? {
        prepared.add_file(Path::new(before.settings.file.name()), &settings)?;
    }
    Ok(())
}

/// Files and folders that are ready to be moved into the project.
struct Prepared {
    /// Has them in [`Self::folder`].
    temporary: TempDir,
    /// Where each of them is now, and its place in the project.
    moves: Vec<(PathBuf, PathBuf)>,
}

impl Prepared {
    fn new(project: &Project) -> Result<Self, Error> {
        let prepared = Self {
            temporary: project.temporary_folder()?,
            moves: Vec::new(),
        };
        create_folder(&prepared.folder())?;
        Ok(prepared)
    }

    fn folder(&self) -> PathBuf {
        self.temporary.path().join("new")
    }

    fn add_file(&mut self, place: &Path, text: &str) -> Result<(), Error> {
        write_file(&self.add(place), text)
    }

    fn add_folder(&mut self, place: &Path) -> Result<PathBuf, Error> {
        create_folder(&self.add(place))
    }

    fn add(&mut self, place: &Path) -> PathBuf {
        let path = self.folder().join(self.moves.len().to_string());
        self.moves.push((path.clone(), place.to_owned()));
        path
    }
}

fn create_folder(folder: &Path) -> Result<PathBuf, Error> {
    fs::create_dir(folder).map_err(|error| in_file(folder, &error))?;
    Ok(folder.to_owned())
}

/// Nothing that the next run would refuse to read.
fn write_file(file: &Path, text: &str) -> Result<(), Error> {
    let written = check_readable(text.len()).and_then(|()| fs::write(file, text));
    written.map_err(|error| in_file(file, &error))
}

fn installed_line(package: &Package) -> String {
    let kind = if package.native.is_empty() {
        ""
    } else {
        ", with native code"
    };
    format!("installed {}{kind}", package.release)
}

/// The settings with the aliases for all packages. `None` if the project has none and needs none: Luau does not take an
/// empty file.
fn updated_settings(
    project: &Project,
    settings: &Settings,
    lock: &Lock,
) -> Result<Option<String>, Error> {
    let text = settings.text.as_deref();
    let wanted = aliases_for(&lock.dependencies, &lock.packages, FROM_PROJECT);
    if text.is_none() && wanted.is_empty() {
        return Ok(None);
    }
    settings
        .file
        .replace(text.unwrap_or_default(), FROM_PROJECT, &wanted)
        .map(Some)
        .map_err(|error| in_file(&project.path(settings.file.name()), &error))
}

fn package_aliases(package: &Package, packages: &Packages) -> Result<String, Error> {
    ConfigurationFile::Json.replace(
        "{}",
        FROM_PACKAGE,
        &aliases_for(&package.dependencies, packages, FROM_PACKAGE),
    )
}

/// What is left over does no harm, so an error here is not one of the installation.
fn remove_unneeded(project: &Project, packages: &Packages, changes: &mut Changes) -> Vec<String> {
    let needed: BTreeMap<_, _> = packages
        .values()
        .map(|package| {
            let folder = project.path("").join(folder_from_project(&package.release));
            (case_insensitive_key(&folder), folder)
        })
        .collect();
    // To some systems, `v1.0.0-RC.1` and `v1.0.0-rc.1` are one folder.
    let is_needed = |folder: &PathBuf| {
        let needed = needed.get(&case_insensitive_key(folder));
        needed.is_some_and(|needed| same_file::is_same_file(needed, folder).unwrap_or(true))
    };
    let installed = match project.installed() {
        Ok(installed) => installed,
        Err(error) => return vec![format!("warning: cannot look for old packages in {error}")],
    };
    let unneeded = installed.into_iter().filter(|folder| !is_needed(folder));
    unneeded
        .map(|folder| match changes.remove(&folder) {
            Ok(()) => format!("removed {}", folder.display()),
            Err(error) => format!("warning: cannot remove {}", in_file(&folder, &error)),
        })
        .collect()
}

/// The name of the folder for a package and then its owner.
fn case_insensitive_key(folder: &Path) -> Vec<OsString> {
    let parts = folder.iter().rev().take(2);
    parts.map(|part| part.to_ascii_lowercase()).collect()
}
