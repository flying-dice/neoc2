use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    path::{Component, Path},
};

use flate2::read::GzDecoder;
use tar::{Archive, EntryType};

use crate::{Error, checksum, system};

/// A package that is larger once unpacked is refused, because all of it is in memory.
const LARGEST: u64 = 1 << 29;

/// The files of a package by their paths, which have `/` on every system.
pub struct Files(BTreeMap<String, Vec<u8>>);

impl Files {
    /// Unpacks what GitHub makes of a tag: all files, in one folder that is left out here. Links are left out too, because
    /// not every system has them, and no file is marked as a program.
    pub fn unpack(archive: &[u8]) -> Result<Self, Error> {
        let mut unpacked = GzDecoder::new(archive).take(LARGEST);
        let files = Self::read(&mut unpacked);
        if unpacked.limit() == 0 {
            return Err(format!("it has more than {} MB", LARGEST >> 20));
        }
        files
    }

    fn read(archive: &mut impl Read) -> Result<Self, Error> {
        let broken = |error: io::Error| format!("the archive is broken: {error}");
        let mut files = BTreeMap::new();
        for entry in Archive::new(archive).entries().map_err(broken)? {
            let mut entry = entry.map_err(broken)?;
            if entry.header().entry_type() != EntryType::Regular {
                continue;
            }
            let path = path_in_package(&entry.path().map_err(broken)?)?;
            let mut content = Vec::new();
            entry.read_to_end(&mut content).map_err(broken)?;
            files.insert(path, content);
        }
        check_names(files.keys())?;
        if let Some(path) = files.keys().find(|path| system::is_library(path)) {
            return Err(format!(
                "it has a native module among its files, `{path}`, while those belong to the release"
            ));
        }
        Ok(Self(files))
    }

    /// One checksum for all names and contents, as `sha256sum` gives it for its own output for the files in the order of
    /// their names. That of the archive would not do: GitHub may compress the same files in another way later.
    pub fn checksum(&self) -> String {
        let lines = self
            .0
            .iter()
            .map(|(path, content)| format!("{}  {path}\n", checksum::of(content)));
        checksum::of(lines.collect::<String>().as_bytes())
    }

    /// `None` if there is no such file, or if it is not a text.
    pub fn text(&self, path: &str) -> Option<&str> {
        str::from_utf8(self.0.get(path)?).ok()
    }

    pub fn has(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }

    /// The paths and texts of the files with this suffix.
    pub fn texts<'a>(&'a self, suffix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        let paths = self.0.keys().filter(move |path| path.ends_with(suffix));
        paths.filter_map(|path| Some((path.as_str(), self.text(path)?)))
    }

    pub fn write(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        for (path, content) in &self.0 {
            let path = folder.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, content)?;
        }
        Ok(())
    }
}

/// Leaves out the first folder. Refuses a path that leads elsewhere, or that only some systems can have.
fn path_in_package(path: &Path) -> Result<String, Error> {
    let refused = || {
        format!(
            "it has a file with the name `{}`, which not every system can have",
            path.display()
        )
    };
    let mut names = Vec::new();
    for part in path.components().skip(1) {
        let Component::Normal(name) = part else {
            return Err(refused());
        };
        let name = name.to_str().ok_or_else(refused)?;
        let is_portable =
            !name.contains(|letter: char| letter.is_control() || r#"\:*?"<>|"#.contains(letter));
        if !is_portable || name.ends_with(['.', ' ']) || is_device(name) {
            return Err(refused());
        }
        names.push(name);
    }
    if names.is_empty() {
        return Err(refused());
    }
    Ok(names.join("/"))
}

/// Whether Windows takes this name for a device, whatever is behind a dot, as in `aux.luau`.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_uppercase();
    let has_number =
        |rest: &str| ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"].contains(&rest);
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || ["COM", "LPT"]
            .iter()
            .any(|port| stem.strip_prefix(port).is_some_and(has_number))
}

/// On Windows and most Macs, one of two such files would replace the other.
fn check_names<'a>(paths: impl Iterator<Item = &'a String>) -> Result<(), Error> {
    let mut seen = BTreeSet::new();
    for path in paths {
        if !seen.insert(path.to_lowercase()) {
            return Err(format!(
                "it has two files with the name `{path}`, in upper and lower case"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, Header};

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
        Files::unpack(&archive(files, Compression::fast()))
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
        assert_eq!(one.checksum(), Files::unpack(&same).unwrap().checksum());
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

    #[test]
    fn nothing_leads_out_of_the_package() {
        for path in ["p/../../x", "p/..", "p", "p/a\\..\\x", "p/C:x", "p/x."] {
            assert!(unpack(&[(path, "")]).is_err(), "{path}");
        }
        // Without its first part, this is an ordinary path in the package.
        assert!(unpack(&[("/etc/x", "")]).unwrap().has("etc/x"));
    }

    #[test]
    fn names_that_are_one_on_some_systems_are_refused() {
        assert!(
            unpack(&[("p/Pears", ""), ("p/pears", "")])
                .err()
                .unwrap()
                .contains("upper and lower case")
        );
    }

    #[test]
    fn what_is_no_archive_is_an_error() {
        assert!(Files::unpack(b"<html>").is_err());
        let cut = archive(&[("p/a", "1")], Compression::fast());
        assert!(Files::unpack(&cut[..cut.len() / 2]).is_err());
    }
}
