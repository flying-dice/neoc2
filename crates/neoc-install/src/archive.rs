use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use tar::{Archive, Builder, EntryType, Header};

use crate::{Error, checksum, disk::in_file, layout::PACKAGES, names, system};

/// In bytes, for the whole archive once it is unpacked, also what is between the files. A larger one is refused, because its files are in
/// memory.
pub const LARGEST_ARCHIVE: u64 = 1 << 29;

/// Longer paths in a package are refused. macOS takes 1024 bytes, with the folders around the package.
const LONGEST_PATH: usize = 900;

/// In a folder that is a package, for whoever works on it.
const LEFT_OUT: [&str; 2] = [".git", PACKAGES];

/// The files of a package by their paths, which have `/` on every system.
pub struct Files {
    contents: BTreeMap<String, Vec<u8>>,
    /// The paths of what is neither a file nor a folder in a folder, such as links, in order. Empty for an archive.
    others: Vec<String>,
}

impl Files {
    /// Unpacks a `.tar.gz`. If all files are in one folder, as in those from GitHub, that is left out. Links are left out too, because
    /// not every system has them, and no file is marked as a program.
    pub fn unpack(archive: impl Read) -> Result<Self, Error> {
        let mut unpacked = GzDecoder::new(archive).take(LARGEST_ARCHIVE + 1);
        let files = Self::read(&mut unpacked).and_then(|files| {
            // Reads the end of the gzip file too, which says whether something is missing or broken.
            io::copy(&mut unpacked, &mut io::sink()).map_err(broken)?;
            Ok(files)
        });
        if unpacked.limit() == 0 {
            return Err(too_large());
        }
        files
    }

    fn read(archive: &mut impl Read) -> Result<Self, Error> {
        let mut files = BTreeMap::new();
        for entry in Archive::new(archive).entries().map_err(broken)? {
            let mut entry = entry.map_err(broken)?;
            if entry.header().entry_type() != EntryType::Regular {
                continue;
            }
            let path = path_in_archive(&entry.path_bytes())?;
            let mut content = Vec::new();
            entry.read_to_end(&mut content).map_err(broken)?;
            if files.insert(path.clone(), content).is_some() {
                return Err(format!("it has two files with the name `{path}`"));
            }
        }
        let start = folder_around(&files).map_or(0, |folder| folder.len() + 1);
        let files = files.into_iter();
        Self::checked(
            files
                .map(|(path, content)| (path[start..].to_owned(), content))
                .collect(),
        )
    }

    /// What is in a folder on this computer, without what belongs to Git and neoc there. Also without the folder of
    /// the `project` that uses it, as an example inside of the package does: neoc changes files in there. `neoc package` leaves out what cargo builds in the same way.
    /// Both paths start alike, without a link that only one of them has.
    /// What is neither a file nor a folder is left out too, and remembered. A file or folder whose name is not Unicode is refused:
    /// as text, two such names can be one.
    pub fn read_folder(folder: &Path, project: &Path) -> Result<Self, Error> {
        let mut files = BTreeMap::new();
        let mut others = Vec::new();
        let mut size = 0;
        let mut open = vec![(folder.to_owned(), String::new())];
        while let Some((folder, path)) = open.pop() {
            let failed = |error: io::Error| in_file(&folder, &error);
            for entry in fs::read_dir(&folder).map_err(failed)? {
                let entry = entry.map_err(failed)?;
                let name = entry.file_name();
                if LEFT_OUT.iter().any(|left_out| name == *left_out) || entry.path() == project {
                    continue;
                }
                let kind = entry.file_type().map_err(failed)?;
                // Exact for files and folders, because of the check below.
                let path = format!("{path}{}", name.to_string_lossy());
                if !kind.is_dir() && !kind.is_file() {
                    others.push(path);
                    continue;
                }
                if name.to_str().is_none() {
                    let what = if kind.is_dir() { "folder" } else { "file" };
                    return Err(format!(
                        "it has a {what} with a name that is not in Unicode, `{path}`"
                    ));
                }
                if kind.is_dir() {
                    open.push((entry.path(), path + "/"));
                } else {
                    let mut content = Vec::new();
                    let file = File::open(entry.path()).map_err(failed)?;
                    let rest = LARGEST_ARCHIVE - size;
                    size += file
                        .take(rest + 1)
                        .read_to_end(&mut content)
                        .map_err(failed)? as u64;
                    if size > LARGEST_ARCHIVE {
                        return Err(too_large());
                    }
                    files.insert(path, content);
                }
            }
        }
        others.sort();
        Ok(Self {
            others,
            ..Self::checked(files)?
        })
    }

    /// Packs the files into a `.tar.gz` that [`Self::unpack`] takes, in this folder. The same files always give the same archive.
    pub fn pack(&self, folder: &str) -> io::Result<Vec<u8>> {
        let mut archive = Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
        for (path, content) in &self.contents {
            // Without a time or a user.
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Regular);
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            archive.append_data(&mut header, format!("{folder}/{path}"), &content[..])?;
        }
        archive.into_inner()?.finish()
    }

    /// Refuses a path that leads elsewhere, or that only some systems can have. Its names are apart by `/` on every system: a `\` is
    /// part of a name, and refused.
    fn checked(files: BTreeMap<String, Vec<u8>>) -> Result<Self, Error> {
        let is_refused =
            |path: &&String| path.len() > LONGEST_PATH || !path.split('/').all(names::is_portable);
        if let Some(path) = files.keys().find(is_refused) {
            return Err(refused(path));
        }
        refuse_names_that_collide(files.keys())?;
        if let Some(path) = files.keys().find(|path| system::is_library(path)) {
            return Err(format!(
                "it has a native module among its files, `{path}`. Its author must take it out of the repository, and attach it to the release as a file of its own, such as `native-x86_64-unknown-linux-gnu.so`"
            ));
        }
        Ok(Self {
            contents: files,
            others: Vec::new(),
        })
    }

    /// One checksum for all names and contents, as `sha256sum` gives it for its own output for the files in the order of
    /// their names. That of the archive would not do: GitHub may compress the same files in another way later.
    ///
    /// Then comes a line for each of [`Self::others`], so that a folder is installed again when they change. No line of a file
    /// begins like that, and a path cannot end it.
    pub fn checksum(&self) -> String {
        let others = self.others.iter();
        let others = others.map(|path| format!("no file {}\n", checksum::of(path.as_bytes())));
        let lines = self.checksum_lines(|_| true).chain(others);
        checksum::of(lines.collect::<String>().as_bytes())
    }

    /// One checksum for all files but this one.
    pub fn checksum_without(&self, left_out: &str) -> String {
        let lines = self.checksum_lines(|path| path != left_out);
        checksum::of(lines.collect::<String>().as_bytes())
    }

    fn checksum_lines(&self, is_wanted: impl Fn(&str) -> bool) -> impl Iterator<Item = String> {
        let files = self.contents.iter();
        let files = files.filter(move |(path, _)| is_wanted(path));
        files.map(|(path, content)| format!("{}  {path}\n", checksum::of(content)))
    }

    /// The paths of all files, in order.
    pub fn paths(&self) -> impl ExactSizeIterator<Item = &str> {
        self.contents.keys().map(String::as_str)
    }

    /// The paths of files that only one of the two has, or that are not the same in both.
    pub fn differences<'a>(&'a self, other: &'a Self) -> BTreeSet<&'a str> {
        let paths = self.paths().chain(other.paths());
        paths
            .filter(|path| self.contents.get(*path) != other.contents.get(*path))
            .collect()
    }

    /// What was left out of a folder because it is neither a file nor a folder.
    pub fn others(&self) -> &[String] {
        &self.others
    }

    pub fn has(&self, path: &str) -> bool {
        self.contents.contains_key(path)
    }

    pub fn has_scripts(&self) -> bool {
        self.contents.keys().any(|path| is_script(path))
    }

    /// The paths and texts of the files with code, without those that are not in UTF-8.
    pub fn scripts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.texts(is_script)
    }

    fn texts(&self, is_wanted: impl Fn(&str) -> bool) -> impl Iterator<Item = (&str, &str)> {
        let files = self.contents.iter();
        let files = files.filter(move |(path, _)| is_wanted(path));
        files.filter_map(|(path, content)| Some((path.as_str(), str::from_utf8(content).ok()?)))
    }

    /// `None` if there is no such file.
    pub fn text(&self, path: &str) -> Result<Option<&str>, Error> {
        let text = self
            .contents
            .get(path)
            .map(|content| str::from_utf8(content));
        text.transpose()
            .map_err(|_| format!("{path}: it is not a text in UTF-8"))
    }

    /// The paths and texts of the files with this name, in any folder and in upper or lower case, without those that are not in UTF-8.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.texts(move |path| {
            let last = path.rsplit('/').next();
            last.is_some_and(|last| last.eq_ignore_ascii_case(name))
        })
    }

    pub fn write(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let mut folders = BTreeSet::new();
        // Some systems take names for one that `refuse_names_that_collide` tells apart, such as a letter with an accent
        // written in two ways. This fails then, instead of replacing a file or putting two folders together.
        for (path, content) in &self.contents {
            for (end, _) in path.match_indices('/') {
                let parent = &path[..end];
                if folders.insert(parent) {
                    fs::create_dir(folder.join(parent))?;
                }
            }
            File::create_new(folder.join(path))?.write_all(content)?;
        }
        Ok(())
    }
}

/// In upper and lower case, as for `require`.
fn is_script(path: &str) -> bool {
    let ending = path.rsplit_once('.').map(|(_, ending)| ending);
    ending.is_some_and(|ending| {
        ["luau", "lua"]
            .iter()
            .any(|known| ending.eq_ignore_ascii_case(known))
    })
}

fn too_large() -> Error {
    format!("it has more than {} MB", LARGEST_ARCHIVE >> 20)
}

fn broken(error: io::Error) -> Error {
    format!("the archive is broken: {error}")
}

/// Without a `./` in front, which `tar` keeps if its user has written it.
fn path_in_archive(path: &[u8]) -> Result<String, Error> {
    let path = str::from_utf8(path).map_err(|_| refused(&String::from_utf8_lossy(path)))?;
    Ok(path.trim_start_matches("./").to_owned())
}

/// The folder that has all files.
fn folder_around(files: &BTreeMap<String, Vec<u8>>) -> Option<&str> {
    let mut folders = files.keys().map(|path| Some(path.split_once('/')?.0));
    let first = folders.next()??;
    folders.all(|folder| folder == Some(first)).then_some(first)
}

fn refused(path: &str) -> Error {
    format!("it has a file with the name `{path}`, which not every system can have")
}

/// On Windows and most Macs, one of two such files would replace the other or stand where the other needs a folder, and two
/// such folders would become one.
fn refuse_names_that_collide<'a>(paths: impl Iterator<Item = &'a String>) -> Result<(), Error> {
    let paths = paths.map(|path| (path.to_lowercase(), path));
    let mut paths: Vec<_> = paths.collect();
    // Those in one folder come one after the other, however it is written.
    paths.sort_by(|(one, _), (other, _)| one.split('/').cmp(other.split('/')));
    for pair in paths.windows(2) {
        let (path, next_path) = (pair[0].1, pair[1].1);
        let mut parts = path.split('/').zip(next_path.split('/'));
        let difference = parts.find(|(part, next_part)| part != next_part);
        // Without a difference, one path is the start of the other: a file is where that needs a folder.
        let collide = difference
            .is_none_or(|(part, next_part)| part.to_lowercase() == next_part.to_lowercase());
        if collide {
            return Err(if difference.is_none() {
                format!("it has a file `{path}`, which `{next_path}` needs as a folder")
            } else {
                format!(
                    "it has two files or folders with one name, in upper and lower case: `{path}` and `{next_path}`"
                )
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(files: &[(&str, &str)], level: Compression) -> Vec<u8> {
        let mut builder = Builder::new(GzEncoder::new(Vec::new(), level));
        for (path, content) in files {
            let mut header = Header::new_gnu();
            // `set_path` refuses what a hostile archive can have.
            header.as_mut_bytes()[..path.len()].copy_from_slice(path.as_bytes());
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, content.as_bytes()).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn unpack(files: &[(&str, &str)]) -> Result<Files, Error> {
        Files::unpack(&*archive(files, Compression::fast()))
    }

    /// A package with one empty file.
    fn only(path: String) -> Result<Files, Error> {
        Files::checked(BTreeMap::from([(path, Vec::new())]))
    }

    #[test]
    fn the_folder_around_all_files_is_left_out() {
        for paths in [
            ["p/init.luau", "p/src/a.luau"],
            ["./p/init.luau", "./p/src/a.luau"],
            ["./init.luau", "./src/a.luau"],
            ["init.luau", "src/a.luau"],
        ] {
            let files = unpack(&paths.map(|path| (path, ""))).unwrap();
            let found: Vec<_> = files.contents.keys().collect();
            assert_eq!(found, ["init.luau", "src/a.luau"], "{paths:?}");
        }
    }

    #[test]
    fn a_name_that_windows_takes_for_a_device_is_refused() {
        for name in [
            "p/aux.luau",
            "p/NUL",
            "p/com1.txt",
            "p/lpt9",
            "p/con .luau",
            "p/a/prn",
        ] {
            assert!(unpack(&[(name, "")]).is_err(), "{name}");
        }
        for name in ["p/console.luau", "p/com10", "p/com", "p/a.aux"] {
            assert!(unpack(&[(name, "")]).is_ok(), "{name}");
        }
    }

    #[test]
    fn the_checksum_is_about_the_files_only() {
        let one = unpack(&[("pears-1/a", "1"), ("pears-1/b", "2")]).unwrap();
        let same = archive(&[("other/b", "2"), ("other/a", "1")], Compression::best());
        assert_eq!(one.checksum(), Files::unpack(&same[..]).unwrap().checksum());
        for other in [
            [("p/a", "2"), ("p/b", "2")],
            [("p/a", "1"), ("p/c", "2")],
            [("p/a", "12"), ("p/b", "")],
        ] {
            assert_ne!(one.checksum(), unpack(&other).unwrap().checksum());
        }
        // printf 1 > a; printf 2 > b; sha256sum a b | sha256sum
        assert_eq!(
            one.checksum(),
            "68c2919f4305e50800082ab7f11eb17d96c7832f59154e97b1d373a5179a63ea"
        );
    }

    #[cfg(unix)]
    fn read_folder(folder: &Path) -> Result<Files, Error> {
        Files::read_folder(folder, &folder.join("example"))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_name_that_is_not_unicode_is_refused() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

        let folder = tempfile::tempdir().unwrap();
        let odd = folder.path().join(OsStr::from_bytes(b"a\xff"));
        fs::write(&odd, "").unwrap();
        let error = read_folder(folder.path()).err().unwrap();
        assert_eq!(
            error,
            "it has a file with a name that is not in Unicode, `a\u{fffd}`"
        );
        fs::remove_file(&odd).unwrap();
        fs::create_dir(&odd).unwrap();
        let error = read_folder(folder.path()).err().unwrap();
        assert_eq!(
            error,
            "it has a folder with a name that is not in Unicode, `a\u{fffd}`"
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_is_no_file_or_folder_is_left_out_and_changes_the_checksum() {
        use std::os::unix::{fs::symlink, net::UnixListener};

        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("init.luau"), "1").unwrap();
        fs::create_dir(path("src")).unwrap();
        let alone = read_folder(folder.path()).unwrap();
        assert_eq!(
            alone.checksum(),
            unpack(&[("init.luau", "1")]).unwrap().checksum()
        );

        symlink("../init.luau", path("src/file")).unwrap();
        let with_link = read_folder(folder.path()).unwrap();
        assert_ne!(with_link.checksum(), alone.checksum());

        symlink("src", path("folder")).unwrap();
        symlink("nowhere", path("broken")).unwrap();
        let _socket = UnixListener::bind(path("socket")).unwrap();
        let files = read_folder(folder.path()).unwrap();
        assert_eq!(files.others(), ["broken", "folder", "socket", "src/file"]);
        assert_eq!(files.contents.keys().collect::<Vec<_>>(), ["init.luau"]);
        assert_ne!(files.checksum(), with_link.checksum());
    }

    #[test]
    fn nothing_leads_out_of_the_package() {
        for path in [
            "p/../../x",
            "p/..",
            "p/",
            "p//x",
            "p/a\\x",
            "p/a\\..\\x",
            "p/C:x",
            "p/x.",
        ] {
            assert!(unpack(&[(path, "")]).is_err(), "{path}");
        }
        // Without its first part, this is an ordinary path in the package.
        let files = unpack(&[("/etc/x", "")]).unwrap();
        assert_eq!(files.text("etc/x"), Ok(Some("")));
    }

    #[test]
    fn names_that_are_one_on_some_systems_are_refused() {
        for other in ["p/pears", "p/pears/init.luau"] {
            let error = unpack(&[("p/Pears", ""), (other, "")]).err().unwrap();
            assert!(error.contains("upper and lower case"), "{other}: {error}");
        }
        // There, these two folders are one.
        assert!(unpack(&[("p/Pears/a", ""), ("p/pears/b", "")]).is_err());
        assert!(unpack(&[("p/pears/a", ""), ("p/pears/b", "")]).is_ok());
    }

    #[test]
    fn a_script_is_known_in_upper_and_lower_case() {
        for path in ["p/init.LUAU", "p/a.Lua", "p/a.b.luau"] {
            let files = unpack(&[(path, "return 1")]).unwrap();
            assert!(files.has_scripts(), "{path}");
            assert_eq!(files.scripts().count(), 1, "{path}");
        }
        assert!(!unpack(&[("p/luau", "")]).unwrap().has_scripts());
    }

    #[test]
    fn a_name_that_not_every_drive_takes_is_refused() {
        assert!(only("水".repeat(85)).is_ok());
        assert!(only("水".repeat(85) + "a").is_err());
    }

    #[test]
    fn a_long_path_is_refused() {
        let path = |length| format!("{}a", "a/".repeat(length / 2));
        assert!(only(path(LONGEST_PATH - 10)).is_ok());
        assert!(only(path(LONGEST_PATH + 10)).is_err());
    }

    #[test]
    fn what_is_packed_is_unpacked_the_same() {
        // Longer than what the header of a file has room for.
        let long = format!("p/{}", "a/".repeat(150) + "b.luau");
        let files = unpack(&[("p/init.luau", "return 1"), ("p/src/é.luau", "")]).unwrap();
        let mut contents = files.contents.clone();
        contents.insert(long, b"long".to_vec());
        let files = Files::checked(contents).unwrap();
        let packed = files.pack("pears-1.0.0").unwrap();
        assert_eq!(packed, files.pack("pears-1.0.0").unwrap());
        let unpacked = Files::unpack(&packed[..]).unwrap();
        assert!(files.differences(&unpacked).is_empty());
        assert_eq!(unpacked.checksum(), files.checksum());
    }

    #[test]
    fn differences_are_named() {
        let one = unpack(&[("p/a", "1"), ("p/b", "1"), ("p/c", "1")]).unwrap();
        let other = unpack(&[("p/b", "2"), ("p/c", "1"), ("p/d", "1")]).unwrap();
        let expected = BTreeSet::from(["a", "b", "d"]);
        assert_eq!(one.differences(&other), expected);
        assert_eq!(other.differences(&one), expected);
        let changed = unpack(&[("p/a", "1"), ("p/b", "2"), ("p/c", "1")]).unwrap();
        assert_eq!(one.checksum_without("b"), changed.checksum_without("b"));
        assert_ne!(one.checksum_without("a"), changed.checksum_without("a"));
    }

    #[test]
    fn what_is_no_archive_is_an_error() {
        assert!(Files::unpack(&b"<html>"[..]).is_err());
        let cut = archive(&[("p/a", "1")], Compression::fast());
        for length in [cut.len() / 2, cut.len() - 1] {
            assert!(Files::unpack(&cut[..length]).is_err(), "{length}");
        }
    }
}
