use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

use tempfile::TempDir;

use crate::{
    Error,
    add::add,
    aliases::ConfigurationFile,
    changes::Changes,
    disk::{check_size, in_file},
    downloads::Downloads,
    layout::{
        FROM_PACKAGE, FROM_PROJECT, PACKAGES, aliases_for_package, aliases_for_project, files_in,
        folder_from_project,
    },
    lock::{self, Lock, Package, Packages},
    manifest::{self, Manifest},
    names::{Dependencies, ReservedAliases},
    project::Project,
    rust_types,
    select::select,
    source::{Line, Source},
    user_files::{Settings, UserFiles},
    web::Web,
};

const IGNORE_ALL: &str = "# Written by `neoc install`, which gets all of this again.\n*\n";

/// What `neoc install` is asked to do.
pub enum Request {
    /// Install what the manifest names.
    All,
    /// The same, but fail if `neoc.lock` does not fit it, instead of changing that.
    Locked,
    /// Add this package, or change its version: `example/pears`, or `example/pears@v1.2.0`, or any other [source](Source).
    Package(String),
}

/// What `neoc install` has done.
pub struct Report {
    /// What was installed and removed, or that nothing was.
    pub lines: Vec<String>,
    /// If the project has types of `@rust/std` for another `neoc`.
    pub warning_for_types: Option<String>,
}

/// Installs into the project around the current directory, completely or not at all. Old packages
/// that cannot be removed are only a warning.
pub fn install(
    request: &Request,
    reserved: &ReservedAliases,
    offered: &[&str],
) -> Result<Report, Error> {
    let project = Project::find()?;
    let before = UserFiles::read(&project)?;
    let mut manifest = before.manifest(&project)?;
    let mut old_lock = before.lock(&project)?;
    let web = Web::new();
    let mut downloads = Downloads::new(&web, &project, reserved, offered)?;
    let added = match request {
        Request::Package(wanted) => {
            let folder = project.current_folder()?;
            Some(add(
                &mut manifest,
                wanted,
                &folder,
                &old_lock,
                &mut downloads,
                reserved,
            )?)
        }
        _ => None,
    };
    // Whoever names one again wants it as it is now.
    let renewed = added.as_ref().map(|added| &added.source);
    let renewed = renewed.filter(|source| source.can_change());
    // Also without `neoc.lock` if the manifest names nothing: there is nothing to lock then, and neoc writes no such file.
    let lock_fits = renewed.is_none()
        && old_lock.dependencies == manifest.dependencies
        && look_into_folders(&mut old_lock, &mut downloads)?;
    // An error here is a warning later, where old packages are removed.
    let nothing_is_installed = || {
        project
            .installed()
            .is_ok_and(|installed| installed.is_empty())
    };
    let has_no_packages = lock_fits && manifest.dependencies.is_empty() && nothing_is_installed();
    if has_no_packages
        && updated_settings(&project, &before.settings, &old_lock, reserved)?
            == before.settings.text
    {
        return Ok(Report {
            lines: vec!["nothing to install".to_owned()],
            warning_for_types: None,
        });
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
        choose_again(&old_lock, &manifest, renewed, &mut downloads)?
    };
    check_native_names(&lock.packages)?;
    let missing = missing_packages(&project, &lock.packages);
    check_installed(&project, &lock.packages, &missing, offered)?;

    // Nothing in the project changes before all of it is ready.
    let mut prepared = Prepared::new(&project)?;
    let mut lines = prepare_packages(
        &missing,
        &lock.packages,
        &mut downloads,
        &mut prepared,
        reserved,
    )?;
    prepare_files(&project, &before, &lock, &mut prepared, reserved)?;
    if matches!(request, Request::Package(_)) {
        prepared.add_file(Path::new(manifest::FILE), manifest.text())?;
    }
    if !lock_fits {
        lines.extend(warnings_for_native_code(&lock));
        prepared.add_file(Path::new(lock::FILE), &lock.text())?;
    }
    lines.extend(change_project(
        &project,
        &before,
        &lock.packages,
        &missing,
        prepared,
    )?);
    lines.extend(added.and_then(|added| added.replaced));
    if lines.is_empty() {
        lines.push("everything is installed".to_owned());
    }
    Ok(Report {
        lines,
        warning_for_types: rust_types::warning_for_version(&lock, reserved),
    })
}

/// Puts everything into its place, unless the project is not as it was `before`. Returns a line for each package that was
/// removed.
fn change_project(
    project: &Project,
    before: &UserFiles,
    packages: &Packages,
    missing: &BTreeSet<&Source>,
    prepared: Prepared,
) -> Result<Vec<String>, Error> {
    // Another `neoc install` changes the project only before this, which the next line notices, or after all of the changes here. An
    // editor can still change its files at any time: `Changes` looks again at each.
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
    changes.keep()?;
    Ok(report)
}

fn missing_packages<'a>(project: &Project, packages: &'a Packages) -> BTreeSet<&'a Source> {
    let missing = packages
        .values()
        .filter(|package| !project.is_installed(package));
    missing.map(|package| &package.source).collect()
}

/// Whether the host has what the native modules need that are there already, which another one can have installed. Those that are missing
/// are checked when they are written.
fn check_installed(
    project: &Project,
    packages: &Packages,
    missing: &BTreeSet<&Source>,
    offered: &[&str],
) -> Result<(), Error> {
    let installed = packages
        .values()
        .filter(|package| !package.native.is_empty() && !missing.contains(&package.source));
    for package in installed {
        let folder = files_in(&folder_from_project(package), &package.source);
        let file = folder.join(manifest::FILE);
        if let Some(text) = project.read(&file.to_string_lossy())? {
            Manifest::parse(&text, &file)?.check_offered(&package.source, offered)?;
        }
    }
    Ok(())
}

/// Finds out what the packages that are folders have in them now. Returns whether they still need what the lock file says.
fn look_into_folders(lock: &mut Lock, downloads: &mut Downloads) -> Result<bool, Error> {
    let mut failed = None;
    for package in lock.packages.values_mut() {
        if matches!(package.source, Source::Folder(_)) {
            let locked = package.record();
            match downloads.describe(&package.source) {
                Ok(now) => *package = now,
                Err(error) => failed = failed.or(Some(error)),
            }
            if package.record() != locked {
                return Ok(false);
            }
        }
    }
    // One can be gone because another does not need it any more. Then the lock file does not fit that one, which is found out above.
    failed.map_or(Ok(true), Err)
}

/// Versions that were locked keep their checksums, so nobody can change one unnoticed. Without those of `renewed`, and of folders.
fn choose_again(
    old: &Lock,
    manifest: &Manifest,
    renewed: Option<&Source>,
    downloads: &mut Downloads,
) -> Result<Lock, Error> {
    let packages = select(&manifest.dependencies, |source| {
        let is_locked = renewed != Some(source) && !matches!(source, Source::Folder(_));
        old.locked(source)
            .filter(|_| is_locked)
            .map_or_else(|| downloads.describe(source), |package| Ok(package.clone()))
    })?;
    Ok(Lock {
        dependencies: manifest.dependencies.clone(),
        packages,
    })
}

/// Scripts are allowed a native module by the name of its repository, so two owners cannot have the same.
fn check_native_names(packages: &Packages) -> Result<(), Error> {
    let mut by_name = BTreeMap::new();
    let native = packages
        .values()
        .filter(|package| !package.native.is_empty());
    for release in native.filter_map(|package| package.source.release()) {
        let repository = &release.repository;
        let other = by_name.insert(repository.name(), repository);
        if let Some(other) = other.filter(|other| *other != repository) {
            return Err(format!(
                "`{other}` and `{repository}` both have native code, and a permission for `{}` would be for both",
                repository.name()
            ));
        }
    }
    Ok(())
}

/// A line for each package with native code that is there in several versions. Two of a library in one process can get in each
/// other's way, unlike two of a file of Luau.
fn warnings_for_native_code(lock: &Lock) -> Vec<String> {
    let mut versions: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (line, package) in &lock.packages {
        if let Some(release) = package.source.release()
            && !package.native.is_empty()
        {
            versions
                .entry(&release.repository)
                .or_default()
                .push((line, package));
        }
    }
    let several = versions.values().filter(|versions| versions.len() > 1);
    let warning = |versions: &Vec<(&Line, &Package)>| {
        let versions = versions.iter().map(|(line, package)| {
            let users = users_of(line, lock).join(" and ");
            format!("`{}` for {users}", package.source)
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
fn users_of(line: &Line, lock: &Lock) -> Vec<String> {
    let names_it = |dependencies: &Dependencies| {
        let mut sources = dependencies.values();
        sources.any(|source| source.line() == *line)
    };
    let project = names_it(&lock.dependencies).then(|| "this project".to_owned());
    let packages = lock.packages.values();
    let packages = packages.filter(|package| names_it(&package.dependencies));
    let packages = packages.map(|package| format!("`{}`", package.source));
    project.into_iter().chain(packages).collect()
}

/// Prepares the packages that are missing, and new aliases for the others. Returns a line for each that was missing, with
/// what else to tell about it.
fn prepare_packages(
    missing: &BTreeSet<&Source>,
    packages: &Packages,
    downloads: &mut Downloads,
    prepared: &mut Prepared,
    reserved: &ReservedAliases,
) -> Result<Vec<String>, Error> {
    let mut report = Vec::new();
    for package in packages.values() {
        let place = folder_from_project(package);
        let aliases = package_aliases(package, packages, reserved)?;
        if !missing.contains(&package.source) {
            // Its dependencies can have other versions now.
            prepared.add_file(&place.join(ConfigurationFile::Json.name()), &aliases)?;
            continue;
        }
        let folder = prepared.add_folder(&place)?;
        write_file(&folder.join(ConfigurationFile::Json.name()), &aliases)?;
        let lines = downloads.write(package, &folder)?;
        report.push(installed_line(package));
        report.extend(lines);
    }
    Ok(report)
}

/// Prepares what makes the packages known to Luau, and unknown to Git.
fn prepare_files(
    project: &Project,
    before: &UserFiles,
    lock: &Lock,
    prepared: &mut Prepared,
    reserved: &ReservedAliases,
) -> Result<(), Error> {
    prepared.add_file(&Path::new(PACKAGES).join(".gitignore"), IGNORE_ALL)?;
    if let Some(settings) = updated_settings(project, &before.settings, lock, reserved)? {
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
    let written = check_size(text.len()).and_then(|()| fs::write(file, text));
    written.map_err(|error| in_file(file, &error))
}

fn installed_line(package: &Package) -> String {
    let kind = if package.native.is_empty() {
        ""
    } else {
        ", with native code"
    };
    let commit = package.commit.as_deref();
    let commit = commit.map_or(String::new(), |commit| format!(" at {}", &commit[..12]));
    format!("installed {}{commit}{kind}", package.source)
}

/// The settings with the aliases for all packages. `None` if the project has none and needs none: Luau does not take an
/// empty file.
fn updated_settings(
    project: &Project,
    settings: &Settings,
    lock: &Lock,
    reserved: &ReservedAliases,
) -> Result<Option<String>, Error> {
    let text = settings.text.as_deref();
    let wanted = aliases_for_project(lock, reserved);
    if text.is_none() && wanted.is_empty() {
        return Ok(None);
    }
    settings
        .file
        .replace_aliases(text.unwrap_or_default(), FROM_PROJECT, &wanted, reserved)
        .map(Some)
        .map_err(|error| in_file(&project.path(settings.file.name()), &error))
}

fn package_aliases(
    package: &Package,
    packages: &Packages,
    reserved: &ReservedAliases,
) -> Result<String, Error> {
    ConfigurationFile::Json.replace_aliases(
        "{}",
        FROM_PACKAGE,
        &aliases_for_package(package, packages, reserved),
        reserved,
    )
}

/// What is left over does no harm, so an error here is not one of the installation.
///
/// Limit: whoever can write to the project between looking for packages and removing them is trusted, as [`disk`](crate::disk) says.
fn remove_unneeded(project: &Project, packages: &Packages, changes: &mut Changes) -> Vec<String> {
    let needed: BTreeMap<_, _> = packages
        .values()
        .map(|package| {
            let folder = project.path("").join(folder_from_project(package));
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
