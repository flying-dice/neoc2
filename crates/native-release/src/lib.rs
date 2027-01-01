//! Puts the native modules that were built of a package into the files of a release, and refuses what would not install or
//! load. It publishes nothing.
//!
//! [`record`] runs on the system that a library is for, [`verify`] and [`stage`] on any, and [`report`] says what has been
//! tried where. `neoc package` uses the first two.

mod library;
mod report;

// The installer is a program only, so these are its files: a release has the names and checksums that it looks for.
#[path = "../../neoc-install/src"]
#[allow(dead_code, unused_imports, reason = "the installer uses all of it")]
mod installer {
    pub mod checksum;
    pub mod system;
}

use std::{
    collections::BTreeSet,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

use installer::{checksum, system};
use neoc_module::files;
use neoc_packages::luau_data::{self, FILE as MANIFEST};
use serde::{Deserialize, Serialize};

pub use report::{Outcome, Results, report};
pub use system::{THIS, asset};

const INIT: &str = "init.luau";

/// What is known of a library, from the system that it was built on. It is the file `SYSTEM.json` beside its asset.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub system: String,
    /// What the library was built of, such as a commit. It is only compared.
    pub source: String,
    /// Of the library.
    pub sha256: String,
    /// Of the `native.luau` of the package.
    pub types_sha256: String,
    /// Whether it has objects, or a function that takes any value, which only a `neoc` with the second interface can have.
    pub needs_v2: bool,
    /// The [kinds](neoc_module::interface::kind) of its functions. Those inside of plain data are only seen in a call.
    pub kinds: BTreeSet<u32>,
    /// All [flags](neoc_module::interface::flag) of its functions together.
    pub flags: u32,
    /// The [names](neoc_module::needs) of what it needs, which the manifest must list.
    pub needs: BTreeSet<String>,
    /// The oldest glibc that loads it, such as `2.34`. Only for Linux with glibc.
    pub glibc: Option<String>,
}

/// A package with native modules, as its folder has it.
pub struct Package {
    pub systems: BTreeSet<String>,
    /// What its manifest lists as `needs`.
    needs: BTreeSet<String>,
    manifest: String,
    /// Where the list of systems is in the manifest.
    list: std::ops::Range<usize>,
    types: Vec<u8>,
}

impl Package {
    /// `native.luau` can also be in the folder `generated`, where `module-bindgen` writes it for `orchard-native`.
    pub fn read(folder: &Path) -> Result<Self, String> {
        let manifest = read(&folder.join(MANIFEST))?;
        let manifest = String::from_utf8(manifest).map_err(|_| "the manifest is not UTF-8")?;
        let file = luau_data::parse(&manifest).map_err(|error| format!("{MANIFEST}: {error}"))?;
        // As the installer, which refuses a package without it.
        if file
            .get("package")
            .and_then(luau_data::Value::table)
            .is_none()
        {
            return Err(format!("{MANIFEST}: it needs a table `package`"));
        }
        let native = file.get("native").and_then(luau_data::Value::table);
        let list = native.and_then(|native| native.get("systems"));
        let no_list = || format!("{MANIFEST}: `native` needs a list `systems`");
        // The installer takes no names in the list.
        let (list, items) = list
            .and_then(|list| Some((list.place.clone(), list.table()?)))
            .filter(|(_, table)| table.fields.is_empty())
            .map(|(place, table)| (place, &table.items))
            .ok_or_else(no_list)?;
        let systems: Option<BTreeSet<_>> = items.iter().map(|item| item.text()).collect();
        let systems = systems
            .filter(|systems| !systems.is_empty())
            .ok_or_else(no_list)?;
        // They are parts of the names of files.
        let is_name = |system: &&str| {
            let mut bytes = system.bytes();
            bytes.all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        };
        if let Some(system) = systems.iter().find(|system| !is_name(system)) {
            return Err(format!(
                "{MANIFEST}: `{system}` is not the name of a system"
            ));
        }
        let needs = native.map(luau_data::needs).transpose();
        let needs = needs.map_err(|error| format!("{MANIFEST}: {error}"))?;
        let types = folder.join(files::TYPES);
        let types = if types.exists() {
            types
        } else {
            folder.join("generated").join(files::TYPES)
        };
        Ok(Self {
            systems: systems.into_iter().map(str::to_owned).collect(),
            needs: needs.unwrap_or_default(),
            list,
            manifest,
            types: read(&types)?,
        })
    }

    /// What the manifest must list instead, if its `needs` is not right. A library that is missing can need more than the others.
    pub fn wrong_needs(&self, records: &[Record], some_are_missing: bool) -> Option<String> {
        let needed = records.iter().flat_map(|record| &record.needs);
        let mut wanted: BTreeSet<_> = needed.collect();
        if some_are_missing {
            wanted.extend(&self.needs);
        }
        (!wanted.iter().copied().eq(&self.needs)).then(|| {
            format!(
                "{MANIFEST}: write `needs = {wanted:?}` in `native`, for what the libraries need"
            )
        })
    }

    /// The manifest with these systems in the place of its own, and everything else as it is.
    fn manifest_for(&self, systems: &[&str]) -> String {
        let list: Vec<_> = systems.iter().map(|system| format!("{system:?}")).collect();
        let mut manifest = self.manifest.clone();
        manifest.replace_range(self.list.clone(), &format!("{{ {} }}", list.join(", ")));
        manifest
    }
}

/// Builds the library of the package with cargo, and writes its asset and record into `assets`. `arguments` are
/// cargo's, such as `--release`. `source` is the caller's name for the checkout that is built, such as its commit:
/// nothing here checks it. This loads the library, which runs its code.
pub fn record(
    package: &Path,
    source: &str,
    assets: &Path,
    arguments: &[impl AsRef<OsStr>],
) -> Result<Record, String> {
    let folder = package;
    let package = Package::read(folder)?;
    let library = library::build(folder, arguments)?;
    let content = read(&library)?;
    let failed = |error| format!("{}: {error}", library.display());
    let glibc = library::check(&content, THIS).map_err(failed)?;
    let uses = library::uses(&library).map_err(failed)?;
    let record = Record {
        system: THIS.to_owned(),
        source: source.to_owned(),
        sha256: checksum::of(&content),
        types_sha256: checksum::of(&package.types),
        needs_v2: uses.needs_v2(),
        needs: uses.needs()?,
        flags: uses.flags,
        kinds: uses.kinds,
        glibc,
    };
    let json = serde_json::to_vec_pretty(&record).map_err(|error| error.to_string())?;
    fs::create_dir_all(assets).map_err(|error| in_file(assets, &error))?;
    write(&assets.join(asset(THIS)), &content)?;
    write(&assets.join(record_name(THIS)), &json)?;
    Ok(record)
}

fn record_name(system: &str) -> String {
    format!("{system}.json")
}

/// What [`stage`] has put into the release, and what it has left out.
#[derive(Debug)]
pub struct Staged {
    pub records: Vec<Record>,
    /// Advertised by the package, without an asset. Only with `allow_missing`.
    pub missing: Vec<String>,
}

/// Writes the files of the package and of its release into `output`, which must not be there yet. It writes all of it or
/// nothing. With `allow_missing`, the manifest only names the systems that have an asset.
///
/// Refuses a manifest whose `needs` is not what the libraries need. With a system left out, it can list more.
///
/// Limits: `needs_v2`, `kinds`, `flags` and `needs` are taken from the record, since only the system of a library can load it. They
/// say what its `neoc` must know, which only a `neoc` that loads it checks. A Windows library for MinGW is not told apart
/// from one for MSVC.
pub fn stage(
    package: &Path,
    assets: &Path,
    source: &str,
    output: &Path,
    allow_missing: bool,
) -> Result<Staged, String> {
    let init = read(&package.join(INIT))?;
    let package = Package::read(package)?;
    if output.symlink_metadata().is_ok() {
        return Err(format!("{} is there already", output.display()));
    }
    let Verified {
        records,
        libraries,
        missing,
    } = verify(&package, assets, source, allow_missing)?;
    write_release(&package, &init, &records, &libraries, output)?;
    Ok(Staged { records, missing })
}

/// What [`verify`] has found in order.
pub struct Verified {
    pub records: Vec<Record>,
    /// The content of each library, in the order of `records`.
    pub libraries: Vec<Vec<u8>>,
    /// Advertised by the package, without an asset. Only with `allow_missing`.
    pub missing: Vec<String>,
}

/// Checks the assets and records of a package, as [`stage`] does before it writes anything. It reads the libraries and never
/// loads them, so it runs on any system.
pub fn verify(
    package: &Package,
    assets: &Path,
    source: &str,
    allow_missing: bool,
) -> Result<Verified, String> {
    let mut mistakes = strangers(package, assets)?;
    let mut records = Vec::new();
    let mut libraries = Vec::new();
    let mut missing = Vec::new();
    for system in &package.systems {
        let paths = [assets.join(asset(system)), assets.join(record_name(system))];
        match paths.each_ref().map(|path| path.exists()) {
            [false, false] if allow_missing => missing.push(system.clone()),
            [false, _] => mistakes.push(format!("{system}: it has no asset `{}`", asset(system))),
            [true, false] => mistakes.push(format!(
                "{system}: it has no record `{}`",
                record_name(system)
            )),
            [true, true] => match checked(package, system, source, &paths) {
                Ok((record, library)) => {
                    records.push(record);
                    libraries.push(library);
                }
                Err(error) => mistakes.push(format!("{system}: {error}")),
            },
        }
    }
    if mistakes.is_empty() && records.is_empty() {
        mistakes.push("no system has an asset".to_owned());
    }
    if mistakes.is_empty() {
        mistakes.extend(package.wrong_needs(&records, !missing.is_empty()));
    }
    if !mistakes.is_empty() {
        return Err(mistakes.join("\n"));
    }
    Ok(Verified {
        records,
        libraries,
        missing,
    })
}

/// What is in `assets` and belongs to no system of the package.
fn strangers(package: &Package, assets: &Path) -> Result<Vec<String>, String> {
    let systems = package.systems.iter();
    let expected: BTreeSet<_> = systems
        .flat_map(|system| [asset(system), record_name(system)])
        .collect();
    let failed = |error| in_file(assets, &error);
    let mut strangers = BTreeSet::new();
    for entry in fs::read_dir(assets).map_err(failed)? {
        let name = entry.map_err(failed)?.file_name();
        let name = name.to_string_lossy().into_owned();
        if !expected.contains(&name) {
            strangers.insert(format!(
                "{name}: it is for no system that the package names"
            ));
        }
    }
    Ok(strangers.into_iter().collect())
}

/// The record and the library of a system, if they are what they say.
fn checked(
    package: &Package,
    system: &str,
    source: &str,
    [library, record]: &[PathBuf; 2],
) -> Result<(Record, Vec<u8>), String> {
    let record: Record = serde_json::from_slice(&read(record)?)
        .map_err(|error| format!("its record is not one: {error}"))?;
    if record.system != system {
        return Err(format!("its record is for {}", record.system));
    }
    if record.source != source {
        return Err(format!(
            "it is stale: built of source `{}`, not `{source}`",
            record.source
        ));
    }
    if record.types_sha256 != checksum::of(&package.types) {
        return Err(format!(
            "it was built for other declarations than the `{}` of the package",
            files::TYPES
        ));
    }
    let library = read(library)?;
    if record.sha256 != checksum::of(&library) {
        return Err("its checksum is not that of its record".to_owned());
    }
    let glibc = library::check(&library, system)?;
    if record.glibc != glibc {
        let shown = |version: &Option<String>| version.clone().unwrap_or_else(|| "none".into());
        return Err(format!(
            "its record says glibc {}, and it needs {}",
            shown(&record.glibc),
            shown(&glibc)
        ));
    }
    Ok((record, library))
}

/// Into a folder beside `output` first, which gets its name once everything is in it.
fn write_release(
    package: &Package,
    init: &[u8],
    records: &[Record],
    libraries: &[Vec<u8>],
    output: &Path,
) -> Result<(), String> {
    let beside = output
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty());
    let beside = beside.unwrap_or(Path::new("."));
    let folder = tempfile::tempdir_in(beside).map_err(|error| in_file(beside, &error))?;
    let systems: Vec<_> = records
        .iter()
        .map(|record| record.system.as_str())
        .collect();
    let manifest = if systems.len() == package.systems.len() {
        package.manifest.clone()
    } else {
        package.manifest_for(&systems)
    };
    let put = |name: &str, content: &[u8]| write(&folder.path().join(name), content);
    put(INIT, init)?;
    put(files::TYPES, &package.types)?;
    put(MANIFEST, manifest.as_bytes())?;
    let mut checksums = String::new();
    for (record, library) in records.iter().zip(libraries) {
        let name = asset(&record.system);
        checksums += &format!("{}  {name}\n", record.sha256);
        put(&name, library)?;
        let json = serde_json::to_vec_pretty(record).map_err(|error| error.to_string())?;
        put(&record_name(&record.system), &json)?;
    }
    put("SHA256SUMS", checksums.as_bytes())?;
    fs::rename(folder.path(), output).map_err(|error| in_file(output, &error))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| in_file(path, &error))
}

fn write(path: &Path, content: &[u8]) -> Result<(), String> {
    fs::write(path, content).map_err(|error| in_file(path, &error))
}

fn in_file(path: &Path, error: &io::Error) -> String {
    format!("{}: {error}", path.display())
}
