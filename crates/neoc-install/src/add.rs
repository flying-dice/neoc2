//! What `neoc install example/pears` adds to the manifest, and by which name.

use crate::{
    Error,
    downloads::Downloads,
    lock::Lock,
    manifest::{self, Manifest},
    names::{Dependencies, ReservedAliases},
    release::{Release, parse_version},
    rust_types,
    source::Source,
};

pub struct Added {
    pub source: Source,
    /// Says which package had the name before, if it can be another one.
    pub replaced: Option<String>,
}

/// Names a package in the manifest. A path in `wanted` starts in `current_folder`, which is named from the project.
pub fn add(
    manifest: &mut Manifest,
    wanted: &str,
    current_folder: &str,
    lock: &Lock,
    downloads: &mut Downloads,
    reserved: &ReservedAliases,
) -> Result<Added, Error> {
    let source = parse(wanted, downloads)?.seen_from(current_folder);
    let name = match known_name(&source, &manifest.dependencies)? {
        Some(name) => name,
        None => new_name(&source, &manifest.dependencies, lock, downloads, reserved)?,
    };
    let known = manifest.dependencies.get(&name);
    let replaced = known
        .filter(|known| !known.is_same_package(&source))
        .map(|known| format!("`{name}` was `{known}`, and is now `{source}`"));
    manifest.set_dependency(&name, &source)?;
    Ok(Added { source, replaced })
}

/// Finds out the version for a repository on GitHub without one.
fn parse(wanted: &str, downloads: &Downloads) -> Result<Source, Error> {
    // As people write a path there.
    let wanted = &if cfg!(windows) {
        wanted.replace('\\', "/")
    } else {
        wanted.to_owned()
    };
    let (repository, version) = match wanted.split_once('@') {
        Some((repository, version)) => (repository, Some(version)),
        None => (wanted.as_str(), None),
    };
    // What has a `:`, a `#` or a path is something else.
    let is_repository = !wanted.contains([':', '#']) && !wanted.starts_with(['.', '/']);
    if !is_repository {
        return wanted.parse();
    }
    let version = version.map(parse_version).transpose()?;
    let repository = repository.parse()?;
    let version = match version {
        Some(version) => version,
        None => downloads.latest(&repository)?,
    };
    Ok(Source::Release(Release {
        repository,
        version,
    }))
}

/// The name that a package has in the manifest, in whatever version.
fn known_name(source: &Source, dependencies: &Dependencies) -> Result<Option<String>, Error> {
    let known: Vec<_> = dependencies
        .iter()
        .filter(|(_, known)| known.is_same_package(source))
        .map(|(name, _)| name.as_str())
        .collect();
    match known.as_slice() {
        [] => Ok(None),
        [name] => Ok(Some((*name).to_owned())),
        several => {
            let names = several.join("` and `");
            Err(format!(
                "{} names `{source}` as `{names}`. Change the version there",
                manifest::FILE
            ))
        }
    }
}

/// What the package calls itself, or else its repository, file or folder.
fn new_name(
    source: &Source,
    dependencies: &Dependencies,
    lock: &Lock,
    downloads: &mut Downloads,
    reserved: &ReservedAliases,
) -> Result<String, Error> {
    let own_name = downloads.fetch_own_name(source, lock.locked(source))?;
    let can_have =
        |name: &String| reserved.check_free(name).is_ok() || rust_types::is_named(name, reserved);
    let name = match own_name.filter(can_have) {
        Some(name) => name,
        None => {
            let name = downloads.name_of(source);
            reserved.check_free(&name)?;
            name
        }
    };
    if let Some((existing_name, existing)) = dependencies
        .iter()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(&name))
    {
        // Another address is often only another version of the same package. Between two repositories on GitHub, neoc can tell.
        if source.repository_on_github().is_none() || existing.repository_on_github().is_none() {
            return Ok(existing_name.clone());
        }
        return Err(format!(
            "`{name}` is already the name of `{existing}`. Give one of them another name in {}",
            manifest::FILE
        ));
    }
    Ok(name)
}
