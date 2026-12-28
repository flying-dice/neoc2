//! The way from one module to another for Lute's `resolveModule`. It differs from the one of `require`: it takes the suffix off every path, and only looks
//! later whether there is a file with any suffix. This is `lute/require/src/modulepath.cpp` of Lute 1.0.0, with what `filevfs.cpp` there does to a path. It has
//! no `unsafe`, and does not call Luau. `typeofModule` also goes this way, and then finds the modules of Lute's library too.
//!
//! Paths are the bytes of `OsStr::as_encoded_bytes`, with a `/` between their parts.

use std::path::Path;

use luau_sys::{NAVIGATE_AMBIGUOUS, NAVIGATE_NOT_FOUND, NAVIGATE_SUCCESS, NavigateResult};

use super::{Files, path_from_bytes};

const SUFFIXES: [&str; 2] = [".luau", ".lua"];
const INIT_SUFFIXES: [&str; 2] = ["/init.luau", "/init.lua"];
/// In the folder where the relative paths of the host start, which has an empty path.
const INIT_FILES: [&str; 2] = ["init.luau", "init.lua"];

#[derive(Clone)]
pub(super) struct ModulePath {
    /// The drive on Windows, such as `C:`, and an empty text elsewhere. Nothing if the host has paths that start at no root.
    root: Option<Vec<u8>>,
    /// On Windows, a script can leave out the drive, as in `/shop`. Then it is not in the result either.
    is_drive_left_out: bool,
    /// Without the suffix of its file, and without the `/` behind the root.
    path: Vec<u8>,
    /// Where it is, if that is not the disk. Then the root is an alias, such as `@std`.
    library: Option<Library>,
}

/// The files that [`Files::library_with_types`] has.
type Library = &'static [(&'static str, &'static str)];

/// What is at the path of a module.
enum Found {
    Nothing,
    Several,
    /// This has to be put behind the path. It is empty for a folder.
    One {
        suffix: &'static str,
    },
}

impl ModulePath {
    /// `path` is from the host. Nothing if there is no module and no folder. `is_drive_left_out` is about the path as the script has written it.
    pub(super) fn new(files: &dyn Files, path: &Path, is_drive_left_out: bool) -> Option<Self> {
        let mut parts = path.as_os_str().as_encoded_bytes().split(is_separator);
        let root = path
            .has_root()
            .then(|| parts.next().unwrap_or_default().to_owned());
        let mut kept: Vec<&[u8]> = Vec::new();
        for part in parts {
            match part {
                b"" | b"." => {}
                name => kept.push(name),
            }
        }
        let path = kept.join(&b'/');
        let module = Self {
            root,
            is_drive_left_out,
            path: without_suffix(&path).to_owned(),
            library: None,
        };
        module.if_there(files)
    }

    /// `alias` is such as `@std`, and `path` what a script has written behind its `/`.
    pub(super) fn in_library(files: &dyn Files, alias: &str, path: &[u8]) -> Option<Self> {
        let path: Vec<_> = path
            .iter()
            .map(|byte| if is_separator(byte) { b'/' } else { *byte })
            .collect();
        let module = Self {
            root: Some(alias.into()),
            is_drive_left_out: false,
            path: without_suffix(&path).to_owned(),
            library: Some(files.library_with_types()),
        };
        module.if_there(files)
    }

    fn if_there(self, files: &dyn Files) -> Option<Self> {
        (!matches!(self.find(files), Found::Nothing)).then_some(self)
    }

    pub(super) fn is_in_library(&self) -> bool {
        self.library.is_some()
    }

    /// The source of its file, if it is in a library.
    pub(super) fn library_source(&self, files: &dyn Files) -> Option<&'static str> {
        let file = self.file(files);
        let mut library = self.library?.iter();
        let (_, source) = library.find(|(path, _)| path.as_bytes() == file)?;
        Some(source)
    }

    fn is_file(&self, files: &dyn Files, path: &[u8]) -> bool {
        if let Some(library) = self.library {
            return library.iter().any(|(file, _)| file.as_bytes() == path);
        }
        path_from_bytes(path)
            .is_some_and(|file| files.real_path(&file).is_some() && !files.is_link(&file))
    }

    fn is_folder(&self, files: &dyn Files, path: &[u8]) -> bool {
        if let Some(library) = self.library {
            let is_inside = |file: &str| {
                let rest = file.as_bytes().strip_prefix(path);
                rest.is_some_and(|rest| rest.starts_with(b"/"))
            };
            return library.iter().any(|(file, _)| is_inside(file));
        }
        path_from_bytes(path)
            .is_some_and(|folder| files.is_directory(&folder) && !files.is_link(&folder))
    }

    pub(super) fn has_root(&self) -> bool {
        self.root.is_some()
    }

    fn with_root(&self) -> Vec<u8> {
        // `C:` is a folder for Lute, but `/` is the empty text.
        if self.is_drive_left_out && self.path.is_empty() {
            return Vec::new();
        }
        let Some(root) = &self.root else {
            return self.path.clone();
        };
        let mut whole = root.clone();
        if !self.path.is_empty() {
            whole.push(b'/');
            whole.extend(&self.path);
        }
        whole
    }

    fn find(&self, files: &dyn Files) -> Found {
        let path = self.with_root();
        let is_file = |suffix: &&str| self.is_file(files, &[&path, suffix.as_bytes()].concat());
        // `/shop/init.luau` is the module `/shop` and has no other name. One in the root itself does, because `path` has no `/` in front then.
        let is_init = self.path.ends_with(b"/init");
        let beside: &[&str] = if is_init { &[] } else { &SUFFIXES };
        let mut found: Vec<_> = beside.iter().copied().filter(is_file).collect();
        if self.is_folder(files, &path) {
            if !found.is_empty() {
                return Found::Several;
            }
            let is_start = self.path.is_empty() && !self.has_root();
            let init = if is_start { INIT_FILES } else { INIT_SUFFIXES };
            found.extend(init.into_iter().filter(is_file));
            if found.is_empty() {
                return Found::One { suffix: "" };
            }
        }
        match found[..] {
            [] => Found::Nothing,
            [suffix] => Found::One { suffix },
            _ => Found::Several,
        }
    }

    fn status(&self, files: &dyn Files) -> NavigateResult {
        match self.find(files) {
            Found::Nothing => NAVIGATE_NOT_FOUND,
            Found::Several => NAVIGATE_AMBIGUOUS,
            Found::One { .. } => NAVIGATE_SUCCESS,
        }
    }

    /// With the suffix of the file. As in Lute, it is empty if there are several.
    pub(super) fn file(&self, files: &dyn Files) -> Vec<u8> {
        match self.find(files) {
            Found::One { suffix } => {
                let mut path = self.with_root();
                if self.is_drive_left_out {
                    let root = self.root.as_ref().map_or(0, Vec::len);
                    path.drain(..root.min(path.len()));
                }
                path.extend(suffix.as_bytes());
                path
            }
            Found::Nothing | Found::Several => Vec::new(),
        }
    }

    pub(super) fn go_to_parent(&mut self, files: &dyn Files) -> NavigateResult {
        if self.path.is_empty() {
            return NAVIGATE_NOT_FOUND;
        }
        let end = self.path.iter().rposition(|&byte| byte == b'/');
        self.path.truncate(end.unwrap_or(0));
        match self.status(files) {
            // On the way up it does not matter which file a folder has for itself.
            NAVIGATE_AMBIGUOUS => NAVIGATE_SUCCESS,
            status => status,
        }
    }

    pub(super) fn go_to_child(&mut self, files: &dyn Files, name: &[u8]) -> NavigateResult {
        // Of a configuration, which is no module.
        if name == b".config" {
            return NAVIGATE_NOT_FOUND;
        }
        if !self.path.is_empty() {
            self.path.push(b'/');
        }
        self.path.extend(name);
        self.status(files)
    }

    /// Goes to a path that starts here. Stays here if a part of it is not there, or is several. What a `..` takes back does not have to be there.
    pub(super) fn go_along(&mut self, files: &dyn Files, path: &[u8]) -> NavigateResult {
        let mut kept: Vec<&[u8]> = Vec::new();
        for part in path.split(is_separator) {
            match part {
                b"" | b"." => {}
                b".." if kept.last().is_some_and(|&last| last != b"..") => _ = kept.pop(),
                part => kept.push(part),
            }
        }
        let mut there = self.clone();
        for part in kept {
            let status = match part {
                b".." => there.go_to_parent(files),
                name => there.go_to_child(files, name),
            };
            if status != NAVIGATE_SUCCESS {
                return NAVIGATE_NOT_FOUND;
            }
        }
        *self = there;
        NAVIGATE_SUCCESS
    }

    /// Where a configuration of this module would be. In Lute that is not always the folder of its file: for `/shop/pears.luau` it is `/shop/pears`, and
    /// for several files the root.
    pub(super) fn configuration_folder(&self, files: &dyn Files) -> Vec<u8> {
        match self.find(files) {
            Found::One { suffix } => {
                let path = [&self.with_root(), suffix.as_bytes()].concat();
                without_suffix(&path).to_owned()
            }
            Found::Nothing | Found::Several => Vec::new(),
        }
    }
}

/// Lute takes both for one on every system.
pub(super) fn is_separator(byte: &u8) -> bool {
    matches!(byte, b'/' | b'\\')
}

fn without_suffix(path: &[u8]) -> &[u8] {
    let mut suffixes = INIT_SUFFIXES.iter().chain(&SUFFIXES);
    let shorter = suffixes.find_map(|suffix| path.strip_suffix(suffix.as_bytes()));
    shorter.unwrap_or(path)
}
