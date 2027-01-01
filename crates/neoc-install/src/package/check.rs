//! Reads a package as `neoc install` will, so that its author sees what is wrong before others get it.

use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::{Component, Path, PathBuf},
};

use native_release::{Package as NativePackage, Record, Verified, asset, verify};
use semver::Version;

use super::{Host, say};
use crate::{
    Error,
    archive::Files,
    disk::in_file,
    downloads::{Contents, note_on_others, starts_in_src},
    lock::Package,
    manifest::{FILE as MANIFEST, Manifest},
    package_aliases::{configurations_without_aliases_of_author, warnings_for_names},
    release::parse_version,
    requested_modules::line_for_requested_modules,
    source::Source,
    visible,
    web::LARGEST_DOWNLOAD,
};

/// What makes a folder a package of cargo, which then builds in its `target`.
const CARGO_MANIFEST: &str = "Cargo.toml";
const TARGET: &str = "target";
/// Where `neoc package build` puts a library and its record.
const ASSETS: &str = "target/neoc-package";

/// A package that can be installed, as far as its files say.
pub struct Checked {
    folder: PathBuf,
    pub name: String,
    pub version: Version,
    /// The `.tar.gz` that an installation takes, and what is in it.
    pub archive: Vec<u8>,
    pub files: Files,
    /// Only if it has native modules.
    pub native: Option<NativePackage>,
    /// What an installation will tell its users, and what the author should know.
    notes: Vec<String>,
}

pub fn run(package: &Path, assets: Option<&Path>, host: &Host) -> Result<(), Error> {
    let checked = Checked::read(package, host)?;
    let folder = checked.assets(assets)?;
    // Without `--assets`, the author may only not have built yet.
    let verified = if checked.native.is_some() && (assets.is_some() || folder.is_dir()) {
        checked.verify(&folder, true)?
    } else {
        None
    };
    checked.tell_notes();
    let count = checked.files.paths().len();
    say(&format!("{} has {count} files:", checked.title()));
    for path in checked.files.paths() {
        say(&format!("  {path}"));
    }
    match (&checked.native, verified) {
        (None, _) => {}
        (Some(native), None) => {
            for system in &native.systems {
                say(&not_built(system));
            }
        }
        (Some(_), Some(verified)) => {
            for record in &verified.records {
                say(&line_for(record));
            }
            for system in &verified.missing {
                say(&not_built(system));
            }
        }
    }
    Ok(())
}

fn not_built(system: &str) -> String {
    format!("{system}: not built yet, and `publish` needs it")
}

/// What is known of a library that is in order.
pub fn line_for(record: &Record) -> String {
    let glibc = record.glibc.as_ref();
    let glibc = glibc.map_or(String::new(), |version| {
        format!(", for glibc {version} or newer")
    });
    format!("{}: the native module fits{glibc}", record.system)
}

impl Checked {
    pub fn read(folder: &Path, host: &Host) -> Result<Self, Error> {
        let has_cargo = folder.join(CARGO_MANIFEST).is_file();
        // Without one, nothing is left out: no entry of a folder is the folder itself.
        let left_out = if has_cargo {
            folder.join(TARGET)
        } else {
            folder.to_owned()
        };
        let files = Files::read_folder(folder, &left_out)
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        for path in files.paths() {
            if path.split('/').any(is_environment) {
                return Err(format!(
                    "remove `{path}` before packaging: an environment file can contain private settings"
                ));
            }
        }
        let (name, version) = name_and_version(folder, &files, host)?;

        let archive = files.pack(&format!("{name}-{version}"));
        let archive = archive.map_err(|error| format!("the archive of `{name}`: {error}"))?;
        if archive.len() as u64 > LARGEST_DOWNLOAD {
            return Err(format!(
                "the archive of `{name}` has more than {} MB, which neoc does not install",
                LARGEST_DOWNLOAD >> 20
            ));
        }
        // From here on it is read as for a user who has only the archive.
        let source = Source::File(archive_name(&name));
        let contents = Contents::unpack(&source, &archive[..], None)?;
        contents.manifest.check_offered(&source, host.offered)?;
        let native = if contents.manifest.systems.is_empty() {
            None
        } else {
            Some(NativePackage::read(folder)?)
        };

        let mut notes: Vec<_> = note_on_others(&files, "the package")
            .map(|note| format!("warning: {note}"))
            .into_iter()
            .collect();
        let configurations = configurations_without_aliases_of_author(&contents.files);
        let package = Package {
            source: source.clone(),
            commit: None,
            version: Some(version.to_string()),
            checksum: contents.files.checksum(),
            starts_in_src: starts_in_src(&contents.files),
            dependencies: contents.manifest.dependencies,
            native: BTreeMap::new(),
        };
        notes.extend(warnings_for_names(
            &package,
            &contents.files,
            &configurations,
            &host.reserved,
        ));
        notes.extend(line_for_requested_modules(&source, &contents.files));
        drop(configurations);
        Ok(Self {
            folder: folder.to_owned(),
            name,
            version,
            archive,
            files: contents.files,
            native,
            notes,
        })
    }

    /// Such as `pears 1.2.0`.
    pub fn title(&self) -> String {
        format!("{} {}", self.name, self.version)
    }

    /// Warnings go to stderr, as the command line promises.
    pub fn tell_notes(&self) {
        for note in &self.notes {
            if note.starts_with("warning: ") {
                let _ = writeln!(io::stderr(), "{}", visible(note));
            } else {
                say(note);
            }
        }
    }

    /// What a library is built of: all files but the manifest, which can get another version or `needs` without a new build.
    pub fn source(&self) -> String {
        self.files.checksum_without(MANIFEST)
    }

    /// The folder for libraries and their records.
    pub fn assets(&self, wanted: Option<&Path>) -> Result<PathBuf, Error> {
        let folder = wanted.map_or_else(|| self.folder.join(ASSETS), Path::to_owned);
        if wanted.is_some() {
            self.expect_outside(&folder, "--assets")?;
        }
        Ok(folder)
    }

    /// Fails for a folder whose files would become files of the package.
    pub fn expect_outside(&self, folder: &Path, option: &str) -> Result<(), Error> {
        let package = real_path(&self.folder)?;
        let real = real_path(folder)?;
        let is_in_target =
            package.join(CARGO_MANIFEST).is_file() && real.starts_with(package.join(TARGET));
        if real.starts_with(&package) && !is_in_target {
            return Err(format!(
                "{option}: {} is in the package, and would become a part of it. Name a folder outside of it",
                folder.display()
            ));
        }
        Ok(())
    }

    /// Checks the libraries in this folder without loading them. `None` if the package has no native modules.
    pub fn verify(&self, assets: &Path, allow_missing: bool) -> Result<Option<Verified>, Error> {
        let Some(native) = &self.native else {
            return Ok(None);
        };
        check_sizes(native, assets)?;
        let verified = verify(native, assets, &self.source(), allow_missing);
        let verified = verified.map_err(|error| {
            format!("{error}\nrun `neoc package build` on each system that is missing or stale, with the same files")
        })?;
        // What is published is what was read, and a file can have grown since its size was looked at.
        for (record, library) in verified.records.iter().zip(&verified.libraries) {
            check_size(&record.system, library.len() as u64)?;
        }
        Ok(Some(verified))
    }
}

/// Whether a file or folder with this name can have private settings in it.
fn is_environment(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == ".env" || (name.starts_with(".env.") && name != ".env.example")
}

/// Refuses a library that an installation would not download, before it is read. [`verify`] says which ones are missing.
fn check_sizes(native: &NativePackage, assets: &Path) -> Result<(), Error> {
    for system in &native.systems {
        if let Ok(file) = assets.join(asset(system)).metadata() {
            check_size(system, file.len())?;
        }
    }
    Ok(())
}

/// For the library of this system, in bytes.
fn check_size(system: &str, size: u64) -> Result<(), Error> {
    if size <= LARGEST_DOWNLOAD {
        return Ok(());
    }
    Err(format!(
        "`{}` has more than {} MB, which neoc does not install. Build it without debug information, such as with `strip = true` in the release profile",
        asset(system),
        LARGEST_DOWNLOAD >> 20
    ))
}

/// The file with a package, in the folder of its version. Its name is the one that scripts are allowed a native module by, so
/// it has no version.
pub fn archive_name(name: &str) -> String {
    format!("{}.tar.gz", name.to_ascii_lowercase())
}

fn name_and_version(folder: &Path, files: &Files, host: &Host) -> Result<(String, Version), Error> {
    let origin = folder.join(MANIFEST);
    let failed = |error: Error| in_file(&origin, &error);
    let manifest = files
        .text(MANIFEST)?
        .ok_or_else(|| failed("there is no such file, and a package needs one".to_owned()))?;
    let manifest = Manifest::parse(manifest, &origin)?;
    let name = manifest.name.ok_or_else(|| {
        failed("its `package` needs a `name`, such as name = \"pears\"".to_owned())
    })?;
    host.reserved.check_free(&name).map_err(failed)?;
    // An archive that no folder can be called after gets another name, and with it another permission.
    if Source::File(archive_name(&name)).name() != name.to_ascii_lowercase() {
        return Err(failed(format!(
            "`{name}` cannot be the name of a package, because not every system can have a folder with it"
        )));
    }
    let version = manifest.version.ok_or_else(|| {
        failed("its `package` needs a text `version`, such as version = \"1.2.0\"".to_owned())
    })?;
    let version = parse_version(&version).map_err(failed)?;
    Ok((name, version))
}

/// Without links and `..`, also if the last folders are not there yet.
fn real_path(path: &Path) -> Result<PathBuf, Error> {
    let failed = |error: io::Error| in_file(path, &error);
    let full = std::path::absolute(path).map_err(failed)?;
    for folder in full.ancestors() {
        let Ok(real) = folder.canonicalize() else {
            continue;
        };
        let rest = full.strip_prefix(folder).unwrap_or(Path::new(""));
        if rest
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        {
            return Ok(real.join(rest));
        }
        break;
    }
    Err(failed(io::ErrorKind::NotFound.into()))
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};

    use neoc_module::needs;
    use neoc_packages::installer::NEOC_ALIASES;
    use tempfile::TempDir;

    use super::*;
    use crate::names::ReservedAliases;

    fn read(folder: &Path) -> Result<Checked, Error> {
        let host = Host {
            reserved: ReservedAliases::parse(NEOC_ALIASES).unwrap(),
            offered: &needs::all(),
        };
        Checked::read(folder, &host)
    }

    fn package(files: &[(&str, &str)]) -> TempDir {
        let folder = TempDir::new().unwrap();
        for (path, text) in files {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        folder
    }

    const PEARS: (&str, &str) = (
        MANIFEST,
        r#"return { package = { name = "Pears", version = "1.2.0" } }"#,
    );

    #[test]
    fn only_what_cargo_builds_is_left_out() {
        let files = [PEARS, ("init.luau", ""), ("target/a.luau", "")];
        let paths = |folder: &TempDir| {
            let checked = read(folder.path()).unwrap();
            checked.files.paths().map(str::to_owned).collect::<Vec<_>>()
        };
        let folder = package(&files);
        assert_eq!(paths(&folder), ["init.luau", MANIFEST, "target/a.luau"]);
        fs::write(folder.path().join(CARGO_MANIFEST), "").unwrap();
        assert_eq!(paths(&folder), [CARGO_MANIFEST, "init.luau", MANIFEST]);
    }

    #[test]
    fn private_settings_are_refused_in_any_folder() {
        for path in [
            ".env",
            "src/.ENV.local",
            ".env/secrets",
            "src/.env.local/deep/secrets",
            ".env/.env.example",
        ] {
            let folder = package(&[PEARS, ("init.luau", ""), (path, "")]);
            let error = read(folder.path()).err().expect(path);
            assert!(error.contains(&format!("remove `{path}`")), "{error}");
        }
        for path in [".env.example", "src/.env.example", ".environment/a", "env"] {
            let folder = package(&[PEARS, ("init.luau", ""), (path, "")]);
            assert!(read(folder.path()).is_ok(), "{path}");
        }
    }

    #[test]
    fn a_library_that_is_too_large_to_install_is_refused() {
        let manifest = r#"return { package = { name = "pears", version = "1.0.0" }, native = { systems = { "a" } } }"#;
        let folder = package(&[
            (MANIFEST, manifest),
            ("init.luau", "return 1"),
            ("native.luau", "return nil"),
        ]);
        let checked = read(folder.path()).unwrap();
        let assets = TempDir::new().unwrap();
        let library = File::create(assets.path().join(asset("a"))).unwrap();
        for (size, expected) in [
            (LARGEST_DOWNLOAD + 1, "`native-a.so` has more than 256 MB"),
            // The next check, so nothing has read all of it.
            (LARGEST_DOWNLOAD, "it has no record"),
        ] {
            library.set_len(size).unwrap();
            for allow_missing in [true, false] {
                let verified = checked.verify(assets.path(), allow_missing);
                let error = verified.err().unwrap();
                assert!(error.contains(expected), "{error}");
            }
        }
    }

    #[test]
    fn a_manifest_that_cannot_be_published_says_why() {
        for (manifest, expected) in [
            ("return {", "loom.config.luau: line 1"),
            ("return {}", "it has no `package`"),
            (
                r#"return { package = { version = "1.0.0" } }"#,
                "needs a `name`",
            ),
            (
                r#"return { package = { name = "pears" } }"#,
                "needs a text `version`",
            ),
            (
                r#"return { package = { name = "pears", version = "1" } }"#,
                "`1` is not a version",
            ),
            (
                r#"return { package = { name = "pears", version = "1.0.0+a" } }"#,
                "no version with a `+`",
            ),
            (
                r#"return { package = { name = "neoc", version = "1.0.0" } }"#,
                "`@neoc` is reserved",
            ),
            (
                r#"return { package = { name = "aux", version = "1.0.0" } }"#,
                "not every system can have a folder",
            ),
            (
                r#"return { package = { name = "pears", version = "1.0.0", dependencies = { plums = "file:../plums" } } }"#,
                "only a package that is a folder itself",
            ),
            (
                r#"return { package = { name = "pears", version = "1.0.0" }, native = { systems = { "a" } } }"#,
                "no `native.luau`",
            ),
        ] {
            let folder = package(&[(MANIFEST, manifest), ("init.luau", "return 1")]);
            let error = read(folder.path()).err().expect(manifest);
            assert!(error.contains(expected), "{error}");
        }
        let folder = package(&[("init.luau", "return 1")]);
        let error = read(folder.path()).err().unwrap();
        assert!(error.contains("there is no such file"), "{error}");
    }

    #[test]
    fn what_is_written_does_not_get_into_the_package() {
        let folder = package(&[PEARS, ("init.luau", "")]);
        let checked = read(folder.path()).unwrap();
        let refuses = |path: &str| {
            let path = folder.path().join(path);
            checked.expect_outside(&path, "--output").is_err()
        };
        assert!(refuses(""));
        assert!(refuses("out/deep"));
        assert!(refuses("target/out"));
        fs::write(folder.path().join(CARGO_MANIFEST), "").unwrap();
        assert!(!refuses("target/out"));
        assert!(refuses("out"));
        let elsewhere = TempDir::new().unwrap();
        let outside = elsewhere.path().join("out");
        assert!(checked.expect_outside(&outside, "--output").is_ok());
    }
}
