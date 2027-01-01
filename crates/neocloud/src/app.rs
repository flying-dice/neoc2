//! What an app is: a name and its files.

use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, File},
    io::{self, Read},
    num::NonZeroU32,
    path::{Path, PathBuf},
};

use flate2::bufread::GzDecoder;
use tar::Archive;

use crate::{
    assets,
    manifest::{self, Manifest},
};

/// The file that runs first, unless a manifest names another one.
pub const MAIN: &str = "main.luau";
const MOST_FILES: usize = 2000;
const MOST_BYTES: usize = 8 << 20;
const LONGEST_NAME: usize = 48;
/// In bytes once it is unpacked, with all that does not count as part of the app.
const LARGEST_ARCHIVE: u64 = 64 << 20;
/// In bytes.
const LARGEST_MANIFEST: u64 = 64 << 10;

#[derive(Clone)]
pub struct App {
    pub name: Name,
    pub files: AppFiles,
    /// Without one, it is a program for Lute's server. With one, it gets only what that names.
    pub manifest: Option<Manifest>,
}

/// The part of a URL that leads to an app.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Name(String);

impl Name {
    /// The rules are those of the NeoCloud before this one, so that a name also fits into the name of a host or a database.
    pub fn new(name: &str) -> Result<Self, String> {
        let is_allowed =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        let is_name = (1..=LONGEST_NAME).contains(&name.len())
            && name.bytes().all(is_allowed)
            && !name.starts_with('-')
            && !name.ends_with('-');
        if !is_name {
            return Err(format!(
                "`{}` is no name for an app: it takes up to {LONGEST_NAME} of `a` to `z`, `0` to `9` and `-` between them",
                name.escape_debug()
            ));
        }
        Ok(Self(name.to_owned()))
    }

    /// This text if it is a name, or else one made from its English letters and digits: `My Shop` gives `my-shop`. Without any, it is `app`.
    pub fn like(text: &str) -> Self {
        if let Ok(name) = Self::new(text) {
            return name;
        }
        let text = text.to_ascii_lowercase();
        let words = text.split(|letter: char| !letter.is_ascii_alphanumeric());
        let words = words.filter(|word| !word.is_empty()).collect::<Vec<_>>();
        let mut name = words.join("-");
        name.truncate(LONGEST_NAME);
        let name = name.trim_end_matches('-');
        Self(if name.is_empty() { "app" } else { name }.to_owned())
    }
}

impl fmt::Display for Name {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Which deployment of an app this is, from 1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Version(NonZeroU32);

impl Version {
    /// Also of an app that is not deployed.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// `None` for 0, which no version has.
    pub fn new(number: u32) -> Option<Self> {
        NonZeroU32::new(number).map(Self)
    }

    pub fn number(self) -> u32 {
        self.0.get()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

/// The contents of the files by their paths from the folder of the app, with `/` on every system.
#[derive(Clone, Default, PartialEq)]
pub struct AppFiles {
    contents: BTreeMap<String, Vec<u8>>,
    size: usize,
}

impl AppFiles {
    fn read_from(folder: &Path) -> Result<Self, String> {
        let mut reading = Reading::default();
        reading.add_folder(folder, "")?;
        reading.finish()
    }

    /// Unpacks a `.tar.gz`.
    fn read_archive(archive: &[u8]) -> Result<Self, String> {
        // One more byte shows that it is too large.
        let mut unpacked = Members(GzDecoder::new(archive)).take(LARGEST_ARCHIVE + 1);
        let mut reading = Reading::default();
        let added = reading.add_archive(&mut unpacked);
        if unpacked.limit() == 0 {
            // It was cut off there, whatever else that looks like.
            let size = LARGEST_ARCHIVE >> 20;
            return Err(format!(
                "the archive has more than {size} MiB once it is unpacked"
            ));
        }
        added?;
        reading.finish()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &[u8])> {
        let contents = self.contents.iter();
        contents.map(|(path, content)| (path.as_str(), content.as_slice()))
    }

    /// Those with Luau in them. A `.luaurc`, the manifest with its `vars` and pages are none.
    pub fn scripts(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.iter().filter(|(path, _)| {
            let extension = Path::new(path).extension();
            extension.is_some_and(|extension| extension == "luau" || extension == "lua")
        })
    }

    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.contents.get(path).map(Vec::as_slice)
    }

    /// The folder of the app itself is the empty path.
    pub fn is_directory(&self, path: &str) -> bool {
        if path.is_empty() {
            return true;
        }
        let inside = format!("{path}/");
        let mut from_there = self.contents.range(inside.clone()..);
        from_there
            .next()
            .is_some_and(|(file, _)| file.starts_with(&inside))
    }

    /// No more than what shows [`Self::add`] that it is too large.
    fn read(&self, file: impl Read) -> io::Result<Vec<u8>> {
        let room = MOST_BYTES - self.size + 1;
        let mut content = Vec::new();
        file.take(room as u64).read_to_end(&mut content)?;
        Ok(content)
    }

    fn add(&mut self, path: String, content: Vec<u8>) -> Result<(), String> {
        self.size += content.len();
        self.contents.insert(path, content);
        if self.contents.len() > MOST_FILES || self.size > MOST_BYTES {
            return Err(format!(
                "an app may have {MOST_FILES} files and {} MiB of them",
                MOST_BYTES >> 20
            ));
        }
        Ok(())
    }
}

/// The files of a folder or an archive, until all have come: only then it is known whether there is a manifest.
#[derive(Default)]
struct Reading {
    /// Those of every app.
    files: AppFiles,
    manifest: Option<Vec<u8>>,
    /// Those in [`assets::FOLDER`], which only count with a manifest. An app without one can have any number of them.
    public: AppFiles,
    /// Why some of these are missing in `public`.
    problem: Option<String>,
}

impl Reading {
    fn finish(self) -> Result<AppFiles, String> {
        let mut files = self.files;
        let Some(manifest) = self.manifest else {
            return Ok(files);
        };
        if let Some(problem) = self.problem {
            return Err(problem);
        }
        files.add(manifest::FILE.to_owned(), manifest)?;
        for (path, content) in self.public.contents {
            files.add(path, content)?;
        }
        Ok(files)
    }

    /// `path` is the one from the app, and empty for its own folder.
    fn add_folder(&mut self, folder: &Path, path: &str) -> Result<(), String> {
        let fail = |file: &Path, error: io::Error| format!("{}: {error}", file.display());
        let entries = fs::read_dir(folder).map_err(|error| fail(folder, error))?;
        for entry in entries {
            let entry = entry.map_err(|error| fail(folder, error))?;
            let kind = entry.file_type().map_err(|error| fail(folder, error))?;
            let file = entry.path();
            // One that is not UTF-8 cannot be written in a script either.
            let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let path = if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}/{name}")
            };
            if kind.is_dir() {
                if !name.starts_with('.') {
                    self.add_folder(&file, &path)?;
                }
                continue;
            }
            self.add_file(path, kind.is_file(), || File::open(&file))?;
        }
        Ok(())
    }

    fn add_archive(&mut self, unpacked: &mut impl Read) -> Result<(), String> {
        let broken = |_| "this is no `.tar.gz`, or a part of it is missing".to_owned();
        for entry in Archive::new(&mut *unpacked).entries().map_err(broken)? {
            let mut entry = entry.map_err(broken)?;
            let kind = entry.header().entry_type();
            // With the names of files as in a folder. `git archive` writes one entry that is no file, about all of them.
            let path = String::from_utf8(entry.path_bytes().into_owned());
            let Some(path) = path.ok().filter(|_| !kind.is_pax_global_extensions()) else {
                continue;
            };
            // `tar` writes `./main.luau` for a file of the folder that it is in.
            let parts = path.split('/').filter(|part| !matches!(*part, "" | "."));
            let path = parts.collect::<Vec<_>>().join("/");
            let is_in_hidden = path
                .rsplit_once('/')
                .is_some_and(|(folder, _)| folder.starts_with('.') || folder.contains("/."));
            if !kind.is_dir() && !is_in_hidden {
                self.add_file(path, kind.is_file(), || Ok(&mut entry))?;
            }
        }
        // The end of the gzip file says whether something is missing.
        io::copy(unpacked, &mut io::sink()).map_err(broken)?;
        Ok(())
    }

    /// If it counts as part of an app. `is_file` is false for a link.
    fn add_file<R: Read>(
        &mut self,
        path: String,
        is_file: bool,
        open: impl FnOnce() -> io::Result<R>,
    ) -> Result<(), String> {
        let kind = kind_of(&path);
        if matches!(kind, Kind::Hidden) {
            return Ok(());
        }
        if !is_file {
            // What it leads to can be anywhere, and need not be there on another computer.
            return Err(format!("`{path}` is a link or no ordinary file"));
        }
        match kind {
            Kind::Source => {
                let content = open().and_then(|file| self.files.read(file));
                let content = content.map_err(|error| format!("{path}: {error}"))?;
                self.files.add(path, content)
            }
            Kind::Native => Err(format!(
                "NeoCloud loads no native modules, such as `{path}`"
            )),
            // Never skipped: without it, the app would get what it does not ask for.
            Kind::Manifest => {
                let mut content = Vec::new();
                let read = open().and_then(|file| {
                    let mut start = file.take(LARGEST_MANIFEST + 1);
                    start.read_to_end(&mut content)
                });
                read.map_err(|error| format!("{path}: {error}"))?;
                if content.len() as u64 > LARGEST_MANIFEST {
                    let size = LARGEST_MANIFEST >> 10;
                    return Err(format!("{path}: it has more than {size} KiB"));
                }
                self.manifest = Some(content);
                Ok(())
            }
            Kind::Public => {
                if self.problem.is_none() {
                    let content = open().and_then(|file| self.public.read(file));
                    let content = content.map_err(|error| format!("{path}: {error}"));
                    let added = content.and_then(|content| self.public.add(path, content));
                    self.problem = added.err();
                }
                Ok(())
            }
            Kind::Hidden | Kind::Other => Ok(()),
        }
    }
}

/// What is in all members of a `.gz`, one after the other. Zeros may follow the last one, since some `tar`s pad what they write to a pipe.
struct Members<'a>(GzDecoder<&'a [u8]>);

impl Read for Members<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let size = self.0.read(buffer)?;
            let rest = *self.0.get_ref();
            // Nothing is read at the end of each member, and an empty one can be before others.
            if size > 0 || buffer.is_empty() || rest.iter().all(|&byte| byte == 0) {
                return Ok(size);
            }
            self.0 = GzDecoder::new(rest);
        }
    }
}

impl From<BTreeMap<String, Vec<u8>>> for AppFiles {
    /// Of an app that was checked before.
    fn from(contents: BTreeMap<String, Vec<u8>>) -> Self {
        let size = contents.values().map(Vec::len).sum();
        Self { contents, size }
    }
}

enum Kind {
    /// What `require` reads.
    Source,
    /// The library of a native module, on any system.
    Native,
    /// Such as those that macOS puts beside others in an archive.
    Hidden,
    Manifest,
    /// Any other file that the server answers with, if the app has a manifest.
    Public,
    Other,
}

fn kind_of(path: &str) -> Kind {
    let name = path.rsplit('/').next().unwrap_or_default();
    if name == ".luaurc" {
        return Kind::Source;
    }
    if name.starts_with('.') {
        return Kind::Hidden;
    }
    match Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
    {
        Some("luau" | "lua") => Kind::Source,
        Some("so" | "dll" | "dylib") => Kind::Native,
        _ if path == manifest::FILE => Kind::Manifest,
        _ if path.starts_with(assets::FOLDER) => Kind::Public,
        _ => Kind::Other,
    }
}

impl App {
    /// However the files have come: from a folder, from an archive or from where they were kept.
    pub fn new(name: Name, files: AppFiles) -> Result<Self, String> {
        let manifest = Manifest::read(&files).map_err(|problem| format!("{name}: {problem}"))?;
        Self::with_manifest(name, files, manifest)
    }

    fn with_manifest(
        name: Name,
        files: AppFiles,
        manifest: Option<Manifest>,
    ) -> Result<Self, String> {
        let of_manifest = manifest.as_ref().and_then(|manifest| manifest.app.as_ref());
        if let Some(app) = of_manifest.filter(|app| **app != name) {
            let file = manifest::FILE;
            return Err(format!("{name}: {file} is for the app `{app}`"));
        }
        // That of a manifest is there.
        if manifest.is_none() && files.get(MAIN).is_none() {
            return Err(format!("{name}: there is no `{MAIN}`"));
        }
        Ok(Self {
            name,
            files,
            manifest,
        })
    }

    /// Its name is the one in the manifest, or else that of the folder.
    pub fn from_folder(folder: &Path) -> Result<Self, String> {
        let real_folder: PathBuf = folder
            .canonicalize()
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        let folder_name = real_folder.file_name().unwrap_or_default();
        let folder_name = folder_name.to_string_lossy();
        let fail = |problem| format!("{folder_name}: {problem}");
        let files = AppFiles::read_from(&real_folder).map_err(fail)?;
        let manifest = Manifest::read(&files).map_err(fail)?;
        let of_manifest = manifest.as_ref().and_then(|manifest| manifest.app.clone());
        let name = match of_manifest {
            Some(name) => name,
            None => Name::new(&folder_name)?,
        };
        Self::with_manifest(name, files, manifest)
    }

    /// Unlike in [`Self::from_folder`], the folder can have any name.
    pub fn from_named_folder(name: Name, folder: &Path) -> Result<Self, String> {
        let files = AppFiles::read_from(folder).map_err(|problem| format!("{name}: {problem}"))?;
        Self::new(name, files)
    }

    /// `archive` is a `.tar.gz` of its folder.
    pub fn from_archive(name: Name, archive: &[u8]) -> Result<Self, String> {
        let files =
            AppFiles::read_archive(archive).map_err(|problem| format!("{name}: {problem}"))?;
        Self::new(name, files)
    }

    /// The path of the file that runs first.
    pub fn entry(&self) -> &str {
        self.manifest
            .as_ref()
            .map_or(MAIN, |manifest| &manifest.entry)
    }

    /// Whether nobody may see what the app says, because it knows values of an operator.
    pub fn hides_messages(&self) -> bool {
        let manifest = self.manifest.as_ref();
        manifest.is_some_and(|manifest| manifest.hides_messages)
    }
}

#[cfg(test)]
mod tests {
    use flate2::{Compression, read, write::GzEncoder};
    use tar::{Builder, EntryType, Header};

    use super::*;

    fn unpack(files: &[(&str, EntryType, &[u8])]) -> Result<AppFiles, String> {
        AppFiles::read_archive(&pack(files))
    }

    fn pack(files: &[(&str, EntryType, &[u8])]) -> Vec<u8> {
        let mut archive = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for (path, kind, content) in files {
            let mut header = Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_size(content.len() as u64);
            archive.append_data(&mut header, path, *content).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn an_archive_has_the_same_files_as_its_folder() {
        let files = unpack(&[
            ("./", EntryType::Directory, b""),
            ("./main.luau", EntryType::Regular, b"1"),
            ("./a/.luaurc", EntryType::Regular, b"2"),
            ("./a/readme.md", EntryType::Regular, b"3"),
            ("./a/._b.luau", EntryType::Regular, b"4"),
            ("./.git/c.luau", EntryType::Regular, b"5"),
            ("./.git/d.luau", EntryType::Symlink, b""),
            ("about all", EntryType::XGlobalHeader, b""),
        ]);
        let files = files.unwrap();
        let expected: [(&str, &[u8]); 2] = [("a/.luaurc", b"2"), (MAIN, b"1")];
        assert_eq!(files.iter().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn public_files_count_only_with_a_manifest() {
        let main = (MAIN, EntryType::Regular, &b""[..]);
        let page = ("public/index.html", EntryType::Regular, &b"<p>"[..]);
        let other = ("notes.txt", EntryType::Regular, &b"private"[..]);
        let hidden = ("public/.env", EntryType::Regular, &b"private"[..]);
        let inner = ("a/neocloud.json", EntryType::Regular, &b"{}"[..]);
        let manifest = (manifest::FILE, EntryType::Regular, &b"{}"[..]);
        let paths = |files: &[_]| {
            let files = unpack(files).unwrap();
            files.iter().map(|(path, _)| path.to_owned()).collect()
        };
        let without: Vec<String> = paths(&[page, main, other, inner]);
        assert_eq!(without, [MAIN]);
        // Also if it comes last.
        for files in [
            [page, main, other, hidden, manifest],
            [manifest, page, hidden, main, other],
        ] {
            let with: Vec<String> = paths(&files);
            assert_eq!(with, [MAIN, manifest::FILE, "public/index.html"]);
        }
    }

    #[test]
    fn scripts_are_only_the_files_with_luau() {
        let files = unpack(&[
            (MAIN, EntryType::Regular, b"1"),
            ("a/b.lua", EntryType::Regular, b"2"),
            (".luaurc", EntryType::Regular, b"{}"),
            (manifest::FILE, EntryType::Regular, b"{}"),
            ("public/index.html", EntryType::Regular, b"<p>"),
        ]);
        let files = files.unwrap();
        assert_eq!(files.iter().count(), 5);
        let expected: [(&str, &[u8]); 2] = [("a/b.lua", b"2"), (MAIN, b"1")];
        assert_eq!(files.scripts().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn a_manifest_is_never_skipped() {
        let main = (MAIN, EntryType::Regular, &b""[..]);
        let large = vec![b' '; LARGEST_MANIFEST as usize + 1];
        let large = (manifest::FILE, EntryType::Regular, &large[..]);
        assert!(unpack(&[main, large]).is_err_and(|problem| problem.contains("64 KiB")));
        let link = (manifest::FILE, EntryType::Symlink, &b""[..]);
        assert!(unpack(&[main, link]).is_err());

        let too_much = vec![0; MOST_BYTES + 1];
        let too_much = ("public/a", EntryType::Regular, &too_much[..]);
        assert!(unpack(&[main, too_much, too_much]).is_ok());
        let manifest = (manifest::FILE, EntryType::Regular, &b"{}"[..]);
        let refused = unpack(&[main, too_much, too_much, manifest]);
        assert!(refused.is_err_and(|problem| problem.contains("8 MiB")));
        // Neither is too much alone.
        let half = vec![b' '; MOST_BYTES / 2 + 1];
        let source = ("a.luau", EntryType::Regular, &half[..]);
        let public = ("public/a", EntryType::Regular, &half[..]);
        assert!(unpack(&[main, source, public]).is_ok());
        assert!(unpack(&[main, source, public, manifest]).is_err());
    }

    #[test]
    fn an_app_is_the_one_that_its_manifest_names() {
        let new = |name, manifest: &str| {
            let files = [(MAIN, ""), (manifest::FILE, manifest)];
            let files = files.map(|(path, content)| (path.to_owned(), content.into()));
            App::new(Name::new(name).unwrap(), BTreeMap::from(files).into())
        };
        let manifest = r#"{ "app": "notes" }"#;
        assert!(new("notes", manifest).is_ok());
        let problem = new("shop", manifest).err();
        let expected = "shop: neocloud.json is for the app `notes`";
        assert_eq!(problem.as_deref(), Some(expected));
        assert!(new("shop", "{}").is_ok());
        assert!(new("shop", "{").is_err());
    }

    #[test]
    fn an_archive_with_a_link_or_a_part_missing_is_refused() {
        let main = (MAIN, EntryType::Regular, &[0; 10_000][..]);
        let link = ("a", EntryType::Symlink, &b""[..]);
        assert!(unpack(&[main]).is_ok());
        assert!(unpack(&[main, link]).is_err());
        let archive = pack(&[main]);
        let part = &archive[..archive.len() - 4];
        assert!(AppFiles::read_archive(part).is_err());
    }

    /// The same as [`pack`], with the tar in gzip members that part at these places.
    fn pack_in_members(files: &[(&str, EntryType, &[u8])], splits: &[usize]) -> Vec<u8> {
        let mut tar = Vec::new();
        io::copy(&mut read::GzDecoder::new(&pack(files)[..]), &mut tar).unwrap();
        let mut members = GzEncoder::new(Vec::new(), Compression::fast());
        let mut start = 0;
        for &end in splits {
            io::copy(&mut &tar[start..end], &mut members).unwrap();
            let done = members.finish().unwrap();
            members = GzEncoder::new(done, Compression::fast());
            start = end;
        }
        io::copy(&mut &tar[start..], &mut members).unwrap();
        members.finish().unwrap()
    }

    #[test]
    fn an_archive_in_several_gzip_members_is_read_to_its_end() {
        let main = (MAIN, EntryType::Regular, &b"1"[..]);
        let other = ("a.luau", EntryType::Regular, &b"2"[..]);
        let expected: [(&str, &[u8]); 2] = [("a.luau", b"2"), (MAIN, b"1")];
        // Behind the head and the content of `main.luau`. Twice makes an empty member.
        for splits in [&[1024][..], &[1024, 1024]] {
            let archive = pack_in_members(&[main, other], splits);
            let files = AppFiles::read_archive(&archive).unwrap();
            assert_eq!(files.iter().collect::<Vec<_>>(), expected, "{splits:?}");
        }
        let archive = pack_in_members(&[main, other], &[1024]);
        assert!(AppFiles::read_archive(&archive[..archive.len() - 4]).is_err());
        // Each member alone is within the limit.
        let zeros = vec![0; LARGEST_ARCHIVE as usize];
        let zeros = ("zeros", EntryType::Regular, &zeros[..]);
        let archive = pack_in_members(&[main, zeros], &[zeros.2.len() / 2]);
        let files = AppFiles::read_archive(&archive);
        assert!(files.is_err_and(|problem| problem.contains("64 MiB")));
    }

    #[test]
    fn only_zeros_may_follow_an_archive() {
        let archive = pack(&[(MAIN, EntryType::Regular, b"1")]);
        let followed_by = |more: &[u8]| AppFiles::read_archive(&[&archive, more].concat());
        assert!(followed_by(&[0; 10_000]).is_ok());
        assert!(followed_by(b"pears").is_err());
        assert!(followed_by(b"\0\0pears").is_err());
    }

    #[test]
    fn a_small_archive_cannot_become_a_large_one() {
        let zeros = vec![0; LARGEST_ARCHIVE as usize];
        let files = unpack(&[
            (MAIN, EntryType::Regular, b""),
            ("zeros", EntryType::Regular, &zeros),
        ]);
        assert!(files.is_err_and(|problem| problem.contains("64 MiB")));
    }

    #[test]
    fn a_name_fits_into_a_url_and_a_host() {
        for name in ["a", "shop-2", &"a".repeat(48)] {
            assert!(Name::new(name).is_ok(), "{name}");
        }
        for name in [
            "",
            "-a",
            "a-",
            "a.b",
            "a/b",
            "a_b",
            "A",
            "\u{e4}",
            &"a".repeat(49),
        ] {
            assert!(Name::new(name).is_err(), "{name}");
        }
    }

    #[test]
    fn every_text_has_a_name_like_it() {
        let long = format!("{}_b", "a".repeat(47));
        for (text, expected) in [
            ("shop--2", "shop--2"),
            ("My Shop", "my-shop"),
            (".tmp_A1.", "tmp-a1"),
            ("\"}\n", "app"),
            ("", "app"),
            (&long, &"a".repeat(47)),
        ] {
            let name = Name::like(text);
            assert_eq!(name.to_string(), expected, "{text}");
            assert_eq!(Name::new(expected), Ok(name), "{text}");
        }
    }

    #[test]
    fn a_folder_is_there_if_something_is_in_it() {
        let mut files = AppFiles::default();
        files.add("a/b.luau".into(), Vec::new()).unwrap();
        files.add("a-b.luau".into(), Vec::new()).unwrap();
        for folder in ["", "a"] {
            assert!(files.is_directory(folder), "{folder}");
        }
        for other in ["a/b.luau", "a/b", "a-b", "b"] {
            assert!(!files.is_directory(other), "{other}");
        }
    }

    #[test]
    fn an_app_has_an_end() {
        let mut files = AppFiles::default();
        files.add("a.luau".into(), vec![0; MOST_BYTES]).unwrap();
        assert!(files.add("b.luau".into(), vec![0]).is_err());
        let mut files = AppFiles::default();
        for number in 0..MOST_FILES {
            files.add(number.to_string(), Vec::new()).unwrap();
        }
        assert!(files.add("one more".into(), Vec::new()).is_err());
    }
}
