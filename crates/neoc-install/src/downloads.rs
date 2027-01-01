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
    git::check_out,
    github::GitHub,
    layout::{files_in, library_in, write_record},
    lock::{self, Package},
    manifest::{self, Manifest},
    names::ReservedAliases,
    package_aliases::{
        Configuration, configurations_without_aliases_of_author, warnings_for_names,
    },
    project::Project,
    release::Repository,
    requested_modules::line_for_requested_modules,
    shown::{end_of_path, list_of},
    source::{Source, is_archive},
    system,
    web::{LARGEST_DOWNLOAD, Web},
};

/// The file in a release with the checksums of its native modules, as `sha256sum` prints them. `neoc package publish` adds that of the archive.
pub const CHECKSUMS: &str = "SHA256SUMS";

/// Gets packages, and keeps each until it is written.
pub struct Downloads<'a> {
    web: &'a Web,
    github: GitHub<'a>,
    project: &'a Project,
    reserved: &'a ReservedAliases,
    /// What the host has for native modules.
    offered: &'a [&'a str],
    /// Not in memory, which many packages could fill.
    archives: BTreeMap<Source, Archive<TempPath>>,
}

/// A `.tar.gz` with a package.
struct Archive<Content> {
    content: Content,
    /// Only from Git.
    commit: Option<String>,
}

impl<'a> Downloads<'a> {
    pub fn new(
        web: &'a Web,
        project: &'a Project,
        reserved: &'a ReservedAliases,
        offered: &'a [&'a str],
    ) -> Result<Self, Error> {
        Ok(Self {
            web,
            github: GitHub::new(web)?,
            project,
            reserved,
            offered,
            archives: BTreeMap::new(),
        })
    }

    pub fn latest(&self, repository: &Repository) -> Result<Version, Error> {
        self.github.latest(repository)
    }

    /// Finds out about a package as it is now.
    pub fn describe(&mut self, source: &Source) -> Result<Package, Error> {
        let Contents {
            files,
            manifest,
            commit,
        } = self.unpack_and_keep(source, None)?;
        let native = if manifest.systems.is_empty() {
            BTreeMap::new()
        } else {
            self.native_checksums(source, &manifest.systems)?
        };
        let version = manifest.version.filter(|_| source.release().is_none());
        Ok(Package {
            source: source.clone(),
            commit,
            version,
            checksum: files.checksum(),
            starts_in_src: starts_in_src(&files),
            dependencies: manifest.dependencies,
            native,
        })
    }

    /// What the package calls itself. Downloads it for that, unless it is there. `Err` if it is not as it was locked: `locked` is what is known about this release already.
    pub fn fetch_own_name(
        &mut self,
        source: &Source,
        locked: Option<&Package>,
    ) -> Result<Option<String>, Error> {
        let contents = self.unpack_and_keep(source, None)?;
        if let Some(locked) = locked.filter(|_| !source.can_change()) {
            contents.check_unchanged(locked)?;
        }
        Ok(contents.manifest.name)
    }

    /// For a package that does not call itself anything. A path such as `..` does not have the name of its folder.
    pub fn name_of(&self, source: &Source) -> String {
        let folder = match source {
            Source::Folder(path) => self.project.path(path).canonicalize().ok(),
            _ => None,
        };
        let name = folder.as_deref().and_then(Path::file_name);
        match name.and_then(|name| name.to_str()) {
            Some(name) => Source::Folder(name.to_owned()).name(),
            None => source.name(),
        }
    }

    /// Keeps the archive, because it will be needed again.
    fn unpack_and_keep(
        &mut self,
        source: &Source,
        commit: Option<&str>,
    ) -> Result<Contents, Error> {
        if let Source::Folder(path) = source {
            return self.read_folder(source, path);
        }
        if let Some(archive) = self.archives.get(source) {
            return Contents::unpack_file(source, archive);
        }
        let archive = self.fetch(source, commit)?;
        let contents = Contents::unpack(source, &archive.content[..], archive.commit.clone())?;
        let kept = Archive {
            content: keep_for_later(&archive.content)?,
            commit: archive.commit,
        };
        self.archives.insert(source.clone(), kept);
        Ok(contents)
    }

    /// Drops the archive that [`Self::unpack_and_keep`] has kept. Downloads one if there is none, or one of another commit.
    fn unpack_and_drop(&mut self, package: &Package) -> Result<Contents, Error> {
        let source = &package.source;
        if let Source::Folder(path) = source {
            return self.read_folder(source, path);
        }
        let kept = self.archives.remove(source);
        if let Some(archive) = kept.filter(|archive| archive.commit == package.commit) {
            return Contents::unpack_file(source, &archive);
        }
        let archive = self.fetch(source, package.commit.as_deref())?;
        Contents::unpack(source, &archive.content[..], archive.commit)
    }

    fn read_folder(&self, source: &Source, path: &str) -> Result<Contents, Error> {
        let folder = self.project.path(path);
        let failed = |error: Error| format!("`{source}`: {error}");
        let real = |path: &Path| path.canonicalize().map_err(|error| in_file(path, &error));
        let folder = real(&folder).map_err(failed)?;
        let project = real(&self.project.path("")).map_err(failed)?;
        if folder == project {
            return Err(failed("a project cannot use itself".to_owned()));
        }
        let files = Files::read_folder(&folder, &project).map_err(failed)?;
        Contents::new(source, files, None)
    }

    /// `commit` is the one that a Git repository must give, whatever a tag or branch leads to now.
    fn fetch(&self, source: &Source, commit: Option<&str>) -> Result<Archive<Vec<u8>>, Error> {
        let failed = |error: Error| format!("`{source}`: {error}");
        let content = match source {
            Source::Release(release) => self.github.archive(release)?,
            Source::Git(git) => {
                let address = git.address(self.github.url());
                let revision = commit.or(git.revision.as_deref());
                let checkout = check_out(&address, revision).map_err(failed)?;
                return Ok(Archive {
                    content: checkout.archive,
                    commit: Some(checkout.commit),
                });
            }
            Source::Web(address) => {
                let content = self.web.download(address).map_err(failed)?;
                content.ok_or_else(|| failed("there is no such file".to_owned()))?
            }
            Source::File(path) | Source::Folder(path) => {
                read_archive(&self.project.path(path)).map_err(failed)?
            }
        };
        Ok(Archive {
            content,
            commit: None,
        })
    }

    /// For every system, so that the lock file is good for all of them.
    fn native_checksums(
        &self,
        source: &Source,
        systems: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, String>, Error> {
        let list = self.release_file(source, CHECKSUMS)?;
        let list = String::from_utf8_lossy(&list);
        let checksums = checksum::parse_list(&list);
        self.check_archive(source, &checksums)?;
        let of_system = |system: &String| {
            let asset = system::asset(system);
            let checksum = checksums.get(&*asset).ok_or_else(|| {
                format!("{CHECKSUMS} of `{source}` has no checksum for `{asset}`")
            })?;
            Ok((system.clone(), checksum.clone()))
        };
        systems.iter().map(of_system).collect()
    }

    /// Whether an archive on this computer, which [`Self::unpack_and_keep`] has kept, is the one that was published with the files
    /// beside it. A list that was written by hand can be for the libraries only, as for a release on GitHub, and then says nothing
    /// about it.
    fn check_archive(
        &self,
        source: &Source,
        checksums: &BTreeMap<&str, String>,
    ) -> Result<(), Error> {
        let Source::File(path) = source else {
            return Ok(());
        };
        let name = path.rsplit('/').next().unwrap_or(path);
        let belongs = match checksums.get(name) {
            Some(expected) => {
                let content = read_archive(&self.archives[source].content);
                let content = content.map_err(|error| format!("`{source}`: {error}"))?;
                checksum::of(&content) == *expected
            }
            None => !checksums.keys().any(|name| is_archive(name)),
        };
        if belongs {
            return Ok(());
        }
        Err(format!(
            "`{source}` is not the archive that {CHECKSUMS} beside it is for. Get all files of one version again, and keep them together"
        ))
    }

    /// A file that was released with the package: an asset on GitHub, or what `neoc package publish` has put beside an archive.
    fn release_file(&self, source: &Source, name: &str) -> Result<Vec<u8>, Error> {
        match source {
            Source::Release(release) => self.github.asset(release, name),
            Source::File(path) => {
                let file = self.project.path(path).with_file_name(name);
                read_archive(&file).map_err(|error| {
                    format!("`{source}` has native modules, and needs `{name}` beside it: {error}")
                })
            }
            _ => Err(format!(
                "`{source}` has native modules, and neoc gets those only from a release on GitHub, or from what `neoc package publish` has written"
            )),
        }
    }

    /// Writes a package into this folder, with the native module for this system. Returns what to tell the user about it.
    pub fn write(&mut self, package: &Package, folder: &Path) -> Result<Vec<String>, Error> {
        let source = &package.source;
        // Known without a download.
        let library = asset_for_this_system(package)?;
        let contents = self.unpack_and_drop(package)?;
        contents.check_unchanged(package)?;
        contents.check_needs(package)?;
        contents.manifest.check_offered(source, self.offered)?;
        // Only now, so that a library that the host cannot load is never asked for.
        let library = library.map(|asset| self.library(&asset)).transpose()?;
        let files = contents.files;

        let in_folder = |error| in_file(folder, &error);
        let place = files_in(folder, source);
        files.write(&place).map_err(in_folder)?;
        let configurations = configurations_without_aliases_of_author(&files);
        for Configuration { path, text, .. } in &configurations {
            fs::write(place.join(path), &**text).map_err(in_folder)?;
        }
        if let Some(library) = library {
            // Never in the place of a file of the package, which can have this name in upper case.
            let path = library_in(folder, source);
            let file = File::create_new(&path).and_then(|mut file| file.write_all(&library));
            file.map_err(|error| in_file(&path, &error))?;
        }
        write_record(folder, package).map_err(in_folder)?;
        let mut lines = warnings_for_names(package, &files, &configurations, self.reserved);
        lines.extend(line_for_requested_modules(source, &files));
        let left_out = note_on_others(&files, &format!("`{source}`"));
        lines.extend(left_out.map(|note| format!("warning: {note}")));
        Ok(lines)
    }

    fn library(&self, wanted: &LibraryAsset) -> Result<Vec<u8>, Error> {
        let LibraryAsset { source, checksum } = wanted;
        let asset = system::asset(system::THIS);
        let library = self.release_file(source, &asset)?;
        verify_checksum(
            &checksum::of(&library),
            checksum,
            &format!("{asset} of {source}"),
            source,
        )?;
        Ok(library)
    }
}

/// The native module of a package for this system, in its release.
struct LibraryAsset<'a> {
    source: &'a Source,
    checksum: &'a str,
}

/// `None` if the package has no native modules. Fails if it has some, and none for this system.
fn asset_for_this_system(package: &Package) -> Result<Option<LibraryAsset<'_>>, Error> {
    let source = &package.source;
    if package.native.is_empty() {
        return Ok(None);
    }
    let Some(checksum) = package.native.get(system::THIS) else {
        let systems: Vec<_> = package.native.keys().map(String::as_str).collect();
        return Err(format!(
            "`{source}` has no native module for {}, only for {}",
            system::THIS,
            systems.join(", ")
        ));
    };
    Ok(Some(LibraryAsset { source, checksum }))
}

/// Names what was left out of a folder, if anything was. `folder` is how the sentence calls that.
pub fn note_on_others(files: &Files, folder: &str) -> Option<String> {
    let paths = files.others().iter();
    let names: Vec<_> = paths
        .map(|path| format!("`{}`", end_of_path(path)))
        .collect();
    (!names.is_empty()).then(|| {
        format!(
            "neoc left out what is no file or folder in {folder}, such as a link: {}",
            list_of(&names)
        )
    })
}

/// What is in a package. Whoever has one knows that it is a package.
pub struct Contents {
    pub files: Files,
    /// An empty one if the package has none. Its dependencies are named as the project would.
    pub manifest: Manifest,
    commit: Option<String>,
}

impl Contents {
    fn unpack_file(source: &Source, archive: &Archive<TempPath>) -> Result<Self, Error> {
        let path = &archive.content;
        let file = File::open(path).map_err(|error| in_file(path, &error))?;
        Self::unpack(source, file, archive.commit.clone())
    }

    pub fn unpack(
        source: &Source,
        archive: impl Read,
        commit: Option<String>,
    ) -> Result<Self, Error> {
        let files = Files::unpack(archive).map_err(|error| format!("`{source}`: {error}"))?;
        Self::new(source, files, commit)
    }

    fn new(source: &Source, files: Files, commit: Option<String>) -> Result<Self, Error> {
        // It can be of use without an `init.luau`: scripts can load its files one by one.
        if !files.has_scripts() {
            // A link can be where one was expected.
            let left_out = note_on_others(&files, "it");
            let left_out = left_out.map_or(String::new(), |note| format!(", and {note}"));
            return Err(format!(
                "`{source}` is not a package: it has no file of Luau{left_out}"
            ));
        }
        let mut manifest = manifest_of(source, &files)?;
        let dependencies = manifest.dependencies.into_iter().map(|(name, used)| {
            let used = used.seen_from_project(source);
            Ok((name, used.map_err(|error| format!("`{source}`: {error}"))?))
        });
        manifest.dependencies = dependencies.collect::<Result<_, Error>>()?;
        Ok(Self {
            files,
            manifest,
            commit,
        })
    }

    fn check_unchanged(&self, locked: &Package) -> Result<(), Error> {
        let source = &locked.source;
        verify_checksum(
            &self.files.checksum(),
            &locked.checksum,
            &source.to_string(),
            source,
        )
    }

    /// Whether the lock file says the same as the files about what the package needs. Somebody can have edited it.
    fn check_needs(&self, locked: &Package) -> Result<(), Error> {
        let Self {
            files, manifest, ..
        } = self;
        if manifest.dependencies == locked.dependencies
            && starts_in_src(files) == locked.starts_in_src
            && manifest.systems.iter().eq(locked.native.keys())
        {
            return Ok(());
        }
        Err(format!(
            "{} does not have what `{}` needs. {}",
            lock::FILE,
            locked.source,
            lock::REPAIR
        ))
    }
}

/// As in Lute, a package can start in its folder `src`.
pub fn starts_in_src(files: &Files) -> bool {
    let starts_in = |folder: &str| {
        let mut names = ["init.luau", "init.lua"].iter();
        names.any(|name| files.has(&format!("{folder}{name}")))
    };
    !starts_in("") && starts_in("src/")
}

/// An empty one if the package has none.
fn manifest_of(source: &Source, files: &Files) -> Result<Manifest, Error> {
    let text = |file| {
        let text = files.text(file);
        text.map_err(|error| format!("{source}/{error}"))
    };
    let Some(manifest) = text(manifest::FILE)? else {
        let mut manifest = Manifest::new(&source.name());
        manifest.name = None;
        return Ok(manifest);
    };
    // Not `join`: this is no path of this system, and looks the same on all of them.
    let origin = format!("{source}/{}", manifest::FILE);
    let manifest = Manifest::parse(manifest, Path::new(&origin))?;
    if !manifest.systems.is_empty() && text(native_files::TYPES)?.is_none() {
        return Err(format!(
            "`{source}` has native modules, but no `{}` with their types",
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

/// Also for the files beside one.
fn read_archive(path: &Path) -> Result<Vec<u8>, Error> {
    let mut content = Vec::new();
    let read =
        File::open(path).and_then(|file| file.take(LARGEST_DOWNLOAD + 1).read_to_end(&mut content));
    read.map_err(|error| error.to_string())?;
    if content.len() as u64 > LARGEST_DOWNLOAD {
        return Err(format!("it has more than {} MB", LARGEST_DOWNLOAD >> 20));
    }
    Ok(content)
}

fn verify_checksum(found: &str, expected: &str, name: &str, source: &Source) -> Result<(), Error> {
    if found == expected {
        return Ok(());
    }
    let reason = match source {
        Source::Release(_) => {
            "Somebody changed the release after it was published, or the download is broken"
                .to_owned()
        }
        Source::Folder(_) => "Its files have changed just now. Run `neoc install` again".to_owned(),
        _ => "It has changed since it was locked. To take it as it is now, run `neoc install` with its source as it is written in your loom.config.luau, in the folder of that. If only another package names it, delete neoc.lock and run `neoc install`"
            .to_owned(),
    };
    Err(format!(
        "{name} is not what it should be: its checksum is {found}, not {expected}. {reason}"
    ))
}
