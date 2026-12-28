//! What `neoc install example/pears` adds to the manifest, and by which name.

use crate::{
    Error,
    downloads::Downloads,
    lock::Lock,
    manifest::{self, Manifest},
    names::{self, Dependencies},
    release::{Release, Repository, parse_version},
    rust_types,
};

/// Names a package in the manifest.
pub fn add(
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
    let own_name = downloads.fetch_own_name(release, lock.locked(release))?;
    let can_have = |name: &String| names::check_free(name).is_ok() || rust_types::is_named(name);
    let name = match own_name.filter(can_have) {
        Some(name) => name,
        None => {
            let name = release.repository.name();
            names::check_free(name)?;
            name.to_owned()
        }
    };
    if let Some((_, existing)) = dependencies
        .iter()
        .find(|(existing_name, _)| existing_name.eq_ignore_ascii_case(&name))
    {
        return Err(format!(
            "`{name}` is already the name of `{existing}`. Give one of them another name in {}",
            manifest::FILE
        ));
    }
    Ok(name)
}
