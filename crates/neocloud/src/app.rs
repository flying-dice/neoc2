//! What an app is: a name and its files.

use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

/// The file that runs first.
pub const MAIN: &str = "main.luau";
const MOST_FILES: usize = 2000;
const MOST_BYTES: usize = 8 << 20;
const LONGEST_NAME: usize = 48;

pub struct App {
    pub name: Name,
    pub files: AppFiles,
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
}

impl fmt::Display for Name {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The contents of the files by their paths from the folder of the app, with `/` on every system.
#[derive(Default)]
pub struct AppFiles {
    contents: BTreeMap<String, Vec<u8>>,
    size: usize,
}

impl AppFiles {
    pub fn read_from(folder: &Path) -> Result<Self, String> {
        let mut files = Self::default();
        files.add_folder(folder, "")?;
        if files.get(MAIN).is_none() {
            return Err(format!("there is no `{MAIN}`"));
        }
        Ok(files)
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
            // Also one that a link leads to.
            if file.is_dir() {
                if name.starts_with('.') {
                    continue;
                }
                if !kind.is_dir() {
                    return Err(is_link(&path));
                }
                self.add_folder(&file, &path)?;
                continue;
            }
            match kind_of(&file) {
                Kind::Source if !kind.is_file() => return Err(is_link(&path)),
                Kind::Source => {
                    let content = self.read(&file).map_err(|error| fail(&file, error))?;
                    self.add(path, content)?;
                }
                Kind::Native => {
                    return Err(format!(
                        "NeoCloud loads no native modules, such as `{path}`"
                    ));
                }
                Kind::Other => {}
            }
        }
        Ok(())
    }

    /// No more than what shows [`Self::add`] that it is too large.
    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let room = MOST_BYTES - self.size + 1;
        let mut content = Vec::new();
        File::open(file)?
            .take(room as u64)
            .read_to_end(&mut content)?;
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

/// What it leads to can be anywhere, and need not be there on another computer.
fn is_link(path: &str) -> String {
    format!("`{path}` is a link or no ordinary file")
}

enum Kind {
    /// What `require` reads.
    Source,
    /// The library of a native module, on any system.
    Native,
    Other,
}

fn kind_of(file: &Path) -> Kind {
    if file.file_name().is_some_and(|name| name == ".luaurc") {
        return Kind::Source;
    }
    match file.extension().and_then(|extension| extension.to_str()) {
        Some("luau" | "lua") => Kind::Source,
        Some("so" | "dll" | "dylib") => Kind::Native,
        _ => Kind::Other,
    }
}

impl App {
    /// Its name is the one of the folder.
    pub fn from_folder(folder: &Path) -> Result<Self, String> {
        let real_folder: PathBuf = folder
            .canonicalize()
            .map_err(|error| format!("{}: {error}", folder.display()))?;
        let name = real_folder.file_name().unwrap_or_default();
        let name = Name::new(&name.to_string_lossy())?;
        let files =
            AppFiles::read_from(&real_folder).map_err(|problem| format!("{name}: {problem}"))?;
        Ok(Self { name, files })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
