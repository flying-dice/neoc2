use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    Error, aliases,
    downloads::Downloads,
    github::GitHub,
    lock::{self, Lock, Package, Packages},
    manifest::{self, Manifest},
    names::{self, Dependencies},
    project::{Changes, FROM_PROJECT, PACKAGES, Project, aliases_for, folder_of, in_file},
    release::{Release, Repository, parse_version},
    select::select,
};

/// The path to the folder of all packages, from the aliases that neoc writes for a package.
const FROM_PACKAGE: &str = "../../..";
const IGNORE_ALL: &str = "# Written by `neoc install`, which gets all of this again.\n*\n";

/// What `neoc install` is asked to do.
pub enum Request {
    /// Install what `neoc.toml` names.
    All,
    /// The same, but fail if `neoc.lock` does not fit it, instead of changing that.
    Locked,
    /// Add this package, or change its version: `example/pears`, or `example/pears@v1.2.0`.
    Package(String),
}

/// Installs into the project around the current directory, completely or not at all. Returns what it did, a line for
/// each package.
pub fn install(request: &Request) -> Result<Vec<String>, Error> {
    let project = Project::find()?;
    let github = GitHub::new();
    let mut manifest = read_manifest(&project)?;
    if let Request::Package(wanted) = request {
        add(&mut manifest, wanted, &github)?;
    }
    let old_lock = read_lock(&project)?;
    let had_dependencies = !old_lock.dependencies.is_empty();
    let mut downloads = Downloads::new(github);
    let lock = if old_lock.dependencies == manifest.dependencies {
        old_lock
    } else if matches!(request, Request::Locked) {
        return Err(format!(
            "{} does not fit {}. Run `neoc install` and commit both",
            lock::FILE,
            manifest::FILE
        ));
    } else {
        update(&old_lock, &manifest, &mut downloads)?
    };
    if lock.dependencies.is_empty() && !had_dependencies {
        return Ok(vec!["nothing to install".to_owned()]);
    }
    write(&project, &manifest, &lock, &mut downloads)
}

fn read_manifest(project: &Project) -> Result<Manifest, Error> {
    let text = project.read(manifest::FILE)?.unwrap_or_default();
    Manifest::parse(&text, &project.path(manifest::FILE))
}

fn read_lock(project: &Project) -> Result<Lock, Error> {
    match project.read(lock::FILE)? {
        Some(text) => Lock::parse(&text, &project.path(lock::FILE)),
        None => Ok(Lock::default()),
    }
}

/// Names a package in the manifest.
fn add(manifest: &mut Manifest, wanted: &str, github: &GitHub) -> Result<(), Error> {
    let (repository, version) = match wanted.split_once('@') {
        Some((repository, version)) => (repository, Some(parse_version(version)?)),
        None => (wanted, None),
    };
    let repository: Repository = repository.parse()?;
    let name = name_for(&repository, &manifest.dependencies)?;
    let version = match version {
        Some(version) => version,
        None => github.latest(&repository)?,
    };
    manifest.set_dependency(
        &name,
        &Release {
            repository,
            version,
        },
    );
    Ok(())
}

/// The name that a repository has in the manifest, or its own if it is new there.
fn name_for(repository: &Repository, dependencies: &Dependencies) -> Result<String, Error> {
    let of_it = |(_, release): &(&String, &Release)| release.repository == *repository;
    let known: Vec<_> = dependencies
        .iter()
        .filter(of_it)
        .map(|(name, _)| name.as_str())
        .collect();
    match known.as_slice() {
        [] => {}
        [name] => return Ok((*name).to_owned()),
        several => {
            let names = several.join("` and `");
            return Err(format!(
                "{} names `{repository}` as `{names}`. Change the version there",
                manifest::FILE
            ));
        }
    }
    let name = repository.name();
    names::check(name)?;
    if let Some((_, other)) = dependencies
        .iter()
        .find(|(other, _)| other.eq_ignore_ascii_case(name))
    {
        return Err(format!(
            "`{name}` is already the name of `{other}`. Give one of them another name in {}",
            manifest::FILE
        ));
    }
    Ok(name.to_owned())
}

/// Chooses the packages again. Versions that were locked keep their checksums, so nobody can change one unnoticed.
fn update(old: &Lock, manifest: &Manifest, downloads: &mut Downloads) -> Result<Lock, Error> {
    let packages = select(&manifest.dependencies, |release| {
        match old.packages.get(&release.line()) {
            Some(package) if package.release == *release => Ok(package.clone()),
            _ => downloads.describe(release),
        }
    })?;
    Ok(Lock {
        dependencies: manifest.dependencies.clone(),
        packages,
    })
}

/// Prepares everything in a temporary folder, then moves it into the project.
fn write(
    project: &Project,
    manifest: &Manifest,
    lock: &Lock,
    downloads: &mut Downloads,
) -> Result<Vec<String>, Error> {
    let project_aliases = project_aliases(project, lock)?;
    let temporary = project.temporary_folder()?;
    let mut prepared = Prepared::new(&temporary.path().join("new"))?;
    let mut report = Vec::new();
    for package in lock.packages.values() {
        let place = folder_of(&package.release);
        let aliases = package_aliases(package, &lock.packages)?;
        if project.has(package) {
            // Its dependencies can have other versions now.
            prepared.add_file(&place.join(aliases::FILE), &aliases)?;
            continue;
        }
        let folder = prepared.add_folder(&place)?;
        write_file(&folder.join(aliases::FILE), &aliases)?;
        let undeclared = downloads.write(package, &folder)?;
        report.push(describe(package));
        report.extend(undeclared.map(|names| {
            format!("  warning: it loads {names}, which its neoc.toml does not name")
        }));
    }
    prepared.add_file(&Path::new(PACKAGES).join(".gitignore"), IGNORE_ALL)?;
    prepared.add_file(Path::new(aliases::FILE), &project_aliases)?;
    prepared.add_file(Path::new(manifest::FILE), &manifest.text())?;
    prepared.add_file(Path::new(lock::FILE), &lock.text())?;
    prepared.move_into(project, &temporary.path().join("old"))?;

    report.extend(remove_unneeded(project, &lock.packages));
    if report.is_empty() {
        report.push("everything is installed".to_owned());
    }
    Ok(report)
}

/// Files and folders that are ready to be moved into the project.
struct Prepared {
    folder: PathBuf,
    /// Where each of them is now, and its place in the project.
    moves: Vec<(PathBuf, PathBuf)>,
}

impl Prepared {
    fn new(folder: &Path) -> Result<Self, Error> {
        Ok(Self {
            folder: create_folder(folder)?,
            moves: Vec::new(),
        })
    }

    fn add_file(&mut self, place: &Path, text: &str) -> Result<(), Error> {
        write_file(&self.add(place), text)
    }

    fn add_folder(&mut self, place: &Path) -> Result<PathBuf, Error> {
        create_folder(&self.add(place))
    }

    fn add(&mut self, place: &Path) -> PathBuf {
        let path = self.folder.join(self.moves.len().to_string());
        self.moves.push((path.clone(), place.to_owned()));
        path
    }

    /// `old` is for what they replace.
    fn move_into(self, project: &Project, old: &Path) -> Result<(), Error> {
        create_folder(old)?;
        let mut changes = Changes::new(project, old);
        for (new, place) in &self.moves {
            if !project.has_same(new, place) {
                changes.put(new, place)?;
            }
        }
        changes.keep();
        Ok(())
    }
}

fn create_folder(folder: &Path) -> Result<PathBuf, Error> {
    fs::create_dir(folder).map_err(|error| in_file(folder, &error))?;
    Ok(folder.to_owned())
}

fn write_file(file: &Path, text: &str) -> Result<(), Error> {
    fs::write(file, text).map_err(|error| in_file(file, &error))
}

fn describe(package: &Package) -> String {
    let kind = if package.native.is_empty() {
        ""
    } else {
        ", with native code"
    };
    format!("installed {}{kind}", package.release)
}

fn project_aliases(project: &Project, lock: &Lock) -> Result<String, Error> {
    let other = project.path(aliases::OTHER_FILE);
    if other.exists() {
        return Err(format!(
            "{}: neoc adds the names of packages to a {} only, and Luau does not take both. Move the settings there",
            other.display(),
            aliases::FILE
        ));
    }
    let text = project.read(aliases::FILE)?.unwrap_or_default();
    let wanted = aliases_for(&lock.dependencies, &lock.packages, FROM_PROJECT);
    aliases::replace(&text, FROM_PROJECT, &wanted)
        .map_err(|error| in_file(&project.path(aliases::FILE), &error))
}

fn package_aliases(package: &Package, packages: &Packages) -> Result<String, Error> {
    aliases::replace(
        "{}",
        FROM_PACKAGE,
        &aliases_for(&package.dependencies, packages, FROM_PACKAGE),
    )
}

/// What is left over does no harm, so an error here is not one of the installation.
fn remove_unneeded(project: &Project, packages: &Packages) -> Vec<String> {
    let needed: Vec<_> = packages
        .values()
        .map(|package| project.path("").join(folder_of(&package.release)))
        .collect();
    let unneeded = project
        .installed()
        .into_iter()
        .filter(|folder| !needed.contains(folder));
    unneeded
        .map(|folder| match fs::remove_dir_all(&folder) {
            Ok(()) => format!("removed {}", folder.display()),
            Err(error) => format!("warning: cannot remove {}", in_file(&folder, &error)),
        })
        .collect()
}
