//! The way from one module to another. This has no `unsafe`, and does not call Luau.

use std::{
    borrow::Cow,
    ffi::{CStr, OsStr, OsString},
    path::{Component, Path, PathBuf},
    rc::Rc,
};

use luau_sys::{
    CONFIG_ABSENT, CONFIG_AMBIGUOUS, CONFIG_PRESENT_JSON, CONFIG_PRESENT_LUAU, ConfigStatus,
    NAVIGATE_AMBIGUOUS, NAVIGATE_NOT_FOUND, NAVIGATE_SUCCESS, NavigateResult,
};

use super::{Files, Module};
use crate::permissions::Permissions;

const SUFFIXES: [&str; 2] = ["luau", "lua"];
/// A folder with this file is a module itself: `/shop/init.luau` is the module `/shop`.
const INIT: &str = "init";
/// The two kinds of file with the aliases of a folder.
const JSON_CONFIGURATION: &str = ".luaurc";
const LUAU_CONFIGURATION: &str = ".config.luau";

/// The module that Luau's library is looking at on its way through the files.
pub(crate) struct Navigator {
    files: Box<dyn Files>,
    modules: &'static [Module],
    permissions: Rc<Permissions>,
    /// Its path, without the suffix of its file.
    path: PathBuf,
    place: Place,
    found: Found,
    /// How many aliases the running `require` has followed.
    followed_aliases: usize,
    /// What is in the configuration that `read_configuration` found, until the library has it. `None` if it
    /// cannot be read.
    configuration: Option<Vec<u8>>,
}

/// Luau's library calls itself for an alias that names another alias, and has no limit of its own.
const MAX_ALIASES: usize = 100;

/// To look for a configuration in each folder around a module takes the square of the length of its path. This is enough
/// for each path of 4,096 bytes, the most that Linux takes, and is looked through in well under a second.
const MAX_FOLDERS_LENGTH: usize = 16 << 20;

/// The names of the folders around a module are longer than [`MAX_FOLDERS_LENGTH`] together.
pub(super) struct PathTooLong;

/// What sets the language mode of the modules below its folder.
pub(super) struct ConfigurationFile {
    /// For [`Navigator::read_located`].
    pub(super) real_path: PathBuf,
    /// Otherwise it is JSON.
    pub(super) is_luau: bool,
}

/// Where a path belongs. The two are never mixed up, even if a file has a path like a Rust module.
#[derive(Clone, Copy)]
enum Place {
    Files,
    Rust,
}

/// A file that is there.
struct File {
    /// The one that the script uses. The way to other files starts here.
    path: PathBuf,
    /// The same for every path that leads to it.
    real_path: PathBuf,
}

/// What there is at the path of a module.
enum Found {
    Nothing,
    Folder,
    File(File),
    Rust(&'static Module),
    Several,
}

/// What a module is made from.
pub(super) enum ModuleSource {
    /// All modules with this name. Each changes those before it.
    Rust(Vec<&'static Module>, Rc<Permissions>),
    File(Vec<u8>),
}

impl Navigator {
    pub(crate) fn new(
        files: Box<dyn Files>,
        modules: &'static [Module],
        permissions: Permissions,
    ) -> Self {
        Self {
            files,
            modules,
            permissions: Rc::new(permissions),
            path: PathBuf::new(),
            place: Place::Files,
            found: Found::Nothing,
            followed_aliases: 0,
            configuration: None,
        }
    }

    pub(super) fn start_at_script(&mut self, name: &Path) -> NavigateResult {
        // Not looked for. Only `require("@self")` asks for the file of the script itself, which has no
        // result yet, so that is an error.
        self.start_at(name, |_, _| Found::Nothing)
    }

    /// Like [`Self::start_at_script`], but it does look for the file of the script itself. Only a file with a
    /// suffix of Luau is found, because a script can ask for any path, and must not learn which others are there.
    pub(super) fn start_to_resolve(&mut self, name: &Path) -> NavigateResult {
        self.start_at(name, |navigator, file| {
            let file = navigator.file_at(file.to_owned());
            file.map_or(Found::Nothing, Found::File)
        })
    }

    /// `find` gets the file only if it has a suffix of Luau.
    fn start_at(&mut self, name: &Path, find: fn(&Self, &Path) -> Found) -> NavigateResult {
        let Some(file) = self.locate(name) else {
            return NAVIGATE_NOT_FOUND;
        };
        let (module, found) = match self.module_path(&file) {
            Some(module) => (module, find(self, &file)),
            None => (file, Found::Nothing),
        };
        self.arrive(module, Place::Files, found);
        self.followed_aliases = 0;
        NAVIGATE_SUCCESS
    }

    fn locate(&self, name: &Path) -> Option<PathBuf> {
        from_host(&self.files.locate(name)?)
    }

    /// The path of the module that this file is: without its suffix, and without the `init` of a folder. `None` if the
    /// file has no suffix of Luau.
    fn module_path(&self, file: &Path) -> Option<PathBuf> {
        let stem = file.file_stem()?;
        let without_suffix = file.with_file_name(stem);
        let mut paths = SUFFIXES
            .iter()
            .map(|suffix| with_suffix(&without_suffix, suffix));
        if !paths.any(|path| self.is_same_but_for_ascii_case(file, &path)) {
            return None;
        }
        if let Some(folder) = self.folder_of_init(file) {
            return Some(folder.to_owned());
        }
        // `..luau` keeps its suffix. Without it, a `.` is left, which is not a name but the folder.
        let has_name = Path::new(stem).file_name().is_some();
        Some(if has_name {
            without_suffix
        } else {
            file.to_owned()
        })
    }

    /// The folder that is the same module as this file, because the file is its `init`. A root has no name to be
    /// loaded by, so a file with this name in it is a module like any other.
    fn folder_of_init<'a>(&self, file: &'a Path) -> Option<&'a Path> {
        let folder = file.parent().filter(|folder| folder.file_name().is_some());
        let init = with_suffix(&file.with_file_name(INIT), file.extension()?);
        folder.filter(|_| self.is_same_but_for_ascii_case(file, &init))
    }

    fn is_luau_configuration(&self, file: &Path) -> bool {
        self.is_same_but_for_ascii_case(file, &file.with_file_name(LUAU_CONFIGURATION))
    }

    /// Whether both paths are the same, also if nothing is there, or their names only differ in upper and lower
    /// case and both lead to one file, as `Init.luau` and `init.luau` do on Windows. A link with another name does
    /// not count.
    fn is_same_but_for_ascii_case(&self, file: &Path, other: &Path) -> bool {
        let names = file.file_name().zip(other.file_name());
        let is_alike = names.is_some_and(|(name, other)| name.eq_ignore_ascii_case(other));
        let is_one_file = || {
            let real_path = self.files.real_path(file);
            real_path.is_some() && real_path == self.files.real_path(other)
        };
        file == other || is_alike && is_one_file()
    }

    fn go_to(&mut self, path: PathBuf, place: Place) -> NavigateResult {
        let found = match place {
            Place::Files => self.find_file(&path),
            Place::Rust => self.find_rust(&path),
        };
        let result = match found {
            // Stays where it was, because Luau's library may go on from there.
            Found::Nothing => return NAVIGATE_NOT_FOUND,
            Found::Several => NAVIGATE_AMBIGUOUS,
            Found::Folder | Found::File(_) | Found::Rust(_) => NAVIGATE_SUCCESS,
        };
        self.arrive(path, place, found);
        result
    }

    fn arrive(&mut self, path: PathBuf, place: Place, found: Found) {
        self.path = path;
        self.place = place;
        self.found = found;
    }

    /// Goes to the path of an alias in a configuration that starts with neither `./`, `../` nor `@`. As in
    /// Lute, it can start in the folder of the configuration, or with `~`. If it is absolute or starts with
    /// `~`, it can also have a suffix.
    pub(super) fn go_to_configured(&mut self, path: &Path) -> NavigateResult {
        if !path.has_root() && !path.starts_with("~") {
            return self.go_to_child(path);
        }
        let Some(path) = self.locate(path) else {
            return NAVIGATE_NOT_FOUND;
        };
        // A folder can have a name with such a suffix too.
        let file = self.file_at(path.clone());
        let Some((file, module)) = file.zip(self.module_path(&path)) else {
            return self.go_to(path, Place::Files);
        };
        if self.is_luau_configuration(&path) {
            return NAVIGATE_NOT_FOUND;
        }
        // The path names this file, so another one with the same name and the other suffix does not matter.
        self.arrive(module, Place::Files, Found::File(file));
        NAVIGATE_SUCCESS
    }

    /// Counts one more alias for the running `require`, and says whether that many are allowed.
    pub(super) fn try_count_alias(&mut self) -> bool {
        self.followed_aliases += 1;
        self.followed_aliases <= MAX_ALIASES
    }

    /// Goes to what the program itself has behind this alias, if anything.
    pub(super) fn go_to_alias(&mut self, name: &str) -> NavigateResult {
        // The library passes the name as it is written if another alias names it.
        let name = &name.to_ascii_lowercase();
        let rust_path = PathBuf::from(format!("@{name}"));
        if self.is_rust_folder(&rust_path) {
            return self.go_to(rust_path, Place::Rust);
        }
        let path = self.files.alias(name, &self.path);
        match path.and_then(|path| from_host(&path)) {
            Some(path) => self.go_to(path, Place::Files),
            None => NAVIGATE_NOT_FOUND,
        }
    }

    fn is_rust_folder(&self, path: &Path) -> bool {
        let is_inside = |name: &Path| name != path && name.starts_with(path);
        // Every path starts with the empty one, but no folder is around the first name.
        !path.as_os_str().is_empty()
            && self
                .modules
                .iter()
                .any(|module| path_of(module.name).is_some_and(|name| is_inside(&name)))
    }

    fn find_rust(&self, path: &Path) -> Found {
        let mut modules = self.modules.iter();
        match modules.find(|module| path_of(module.name).as_deref() == Some(path)) {
            Some(module) => Found::Rust(module),
            None if self.is_rust_folder(path) => Found::Folder,
            None => Found::Nothing,
        }
    }

    pub(super) fn go_to_parent(&mut self) -> NavigateResult {
        let Some(parent) = self.path.parent().map(Path::to_owned) else {
            return NAVIGATE_NOT_FOUND;
        };
        match self.go_to(parent, self.place) {
            // On the way up it does not matter which file a folder has for itself.
            NAVIGATE_AMBIGUOUS => NAVIGATE_SUCCESS,
            result => result,
        }
    }

    pub(super) fn go_to_child(&mut self, name: &Path) -> NavigateResult {
        let mut path = self.path.clone();
        // An alias in a configuration can have more than one name in it.
        for part in name.components() {
            match part {
                Component::Normal(name) if is_name_alone(name) => path.push(name),
                Component::CurDir => {}
                Component::ParentDir if path.pop() => {}
                // A name that would lead to another drive, or what is above a root.
                _ => return NAVIGATE_NOT_FOUND,
            }
        }
        self.go_to(path, self.place)
    }

    fn find_file(&self, path: &Path) -> Found {
        let is_folder = self.files.is_directory(path);
        let nothing_else = if is_folder {
            Found::Folder
        } else {
            Found::Nothing
        };
        // A root has no name, so there is no file next to it, and a file in it is not the one of its folder.
        if path.file_name().is_none() {
            return nothing_else;
        }
        let mut files = self.files_with_suffixes(path);
        // These two belong to their folder, and are no modules of their own.
        files.retain(|File { path, .. }| {
            self.folder_of_init(path).is_none() && !self.is_luau_configuration(path)
        });
        if is_folder {
            if !files.is_empty() {
                return Found::Several;
            }
            files = self.files_with_suffixes(&path.join(INIT));
        }
        if files.len() > 1 {
            return Found::Several;
        }
        files.pop().map_or(nothing_else, Found::File)
    }

    /// The files that there are for this path without a suffix.
    fn files_with_suffixes(&self, path: &Path) -> Vec<File> {
        let paths = SUFFIXES.iter().map(|suffix| with_suffix(path, suffix));
        paths.filter_map(|path| self.file_at(path)).collect()
    }

    fn file_at(&self, path: PathBuf) -> Option<File> {
        let real_path = self.files.real_path(&path)?;
        Some(File { path, real_path })
    }

    /// How errors show the module. For a file it is also how `start_at_script` gets it back.
    pub(super) fn chunk_name(&self) -> Option<Vec<u8>> {
        self.tagged_name(|file| self.files.name(&file.path))
    }

    /// What tells the module from all others.
    pub(super) fn cache_key(&self) -> Option<Vec<u8>> {
        self.tagged_name(|file| file.real_path.clone())
    }

    /// The whole path of the file of the module, with a `/` between its parts, or the name of a Rust module. `None` for a
    /// path with a zero byte, as in [`Self::sign_and_name`].
    pub(super) fn resolved_path(&self) -> Option<Vec<u8>> {
        let (_, mut path) = self.sign_and_name(|file| file.path.clone())?;
        if cfg!(windows) {
            for byte in &mut path {
                if *byte == b'\\' {
                    *byte = b'/';
                }
            }
        }
        Some(path)
    }

    /// The name of the module behind the sign for its kind, see [`Self::sign_and_name`].
    fn tagged_name(&self, name_of: impl FnOnce(&File) -> PathBuf) -> Option<Vec<u8>> {
        let (sign, name) = self.sign_and_name(name_of)?;
        Some([&[sign][..], &name].concat())
    }

    /// The name of the module, and the sign for its kind: `@` for a file, and `=` for a Rust module. `None` for a path with
    /// a zero byte, where Luau's library would cut it. No disk has one, but another host could.
    fn sign_and_name(&self, name_of: impl FnOnce(&File) -> PathBuf) -> Option<(u8, Vec<u8>)> {
        let (sign, name) = match &self.found {
            Found::File(file) => (b'@', name_of(file).into_os_string().into_encoded_bytes()),
            Found::Rust(module) => (b'=', module.name.to_bytes().to_owned()),
            Found::Nothing | Found::Folder | Found::Several => return None,
        };
        (!name.contains(&0)).then_some((sign, name))
    }

    pub(super) fn is_module_present(&self) -> bool {
        matches!(self.found, Found::File(_) | Found::Rust(_))
    }

    /// What to load for the module that was found, or why it cannot be loaded.
    pub(super) fn source(&self) -> Result<ModuleSource, String> {
        match &self.found {
            Found::Rust(found) => {
                let same = self.modules.iter().filter(|other| other.name == found.name);
                Ok(ModuleSource::Rust(
                    same.collect(),
                    Rc::clone(&self.permissions),
                ))
            }
            Found::File(File { path, real_path }) => {
                let source = self.files.read(real_path).map(ModuleSource::File);
                source.map_err(|error| format!("could not read '{}': {error}", path.display()))
            }
            Found::Nothing | Found::Folder | Found::Several => Err("no module".to_owned()),
        }
    }

    /// What is in the file with this name, or `None` if it cannot be read. The name can come from [`Self::resolved_path`],
    /// or from a script. The module that was found last does not matter.
    pub(super) fn read(&self, name: &Path) -> Option<Vec<u8>> {
        self.read_located(&self.file_named(name)?.real_path)
    }

    /// The same for a file from [`Self::configurations_around`].
    pub(super) fn read_located(&self, file: &Path) -> Option<Vec<u8>> {
        self.files.read(file).ok()
    }

    fn file_named(&self, name: &Path) -> Option<File> {
        self.file_at(self.locate(name)?)
    }

    pub(super) fn is_at_rust_module(&self) -> bool {
        matches!(self.found, Found::Rust(_))
    }

    /// The configurations of all folders around the module with this name, from the outermost to the closest. As in Lute, the working
    /// folder is the outermost for a relative name, and a folder with two is left out. The module that was found last does not matter.
    pub(super) fn configurations_around(
        &self,
        name: &Path,
    ) -> Result<Vec<ConfigurationFile>, PathTooLong> {
        let module = without_detours(name);
        let mut length = 0;
        let mut found = Vec::new();
        for folder in module.ancestors().skip(1) {
            length += folder.as_os_str().len();
            if length > MAX_FOLDERS_LENGTH {
                return Err(PathTooLong);
            }
            let find_file = |name: &str| self.file_named(&folder.join(name));
            let (status, file) = configuration_of(find_file);
            if let Some(file) = file {
                found.push(ConfigurationFile {
                    real_path: file.real_path,
                    is_luau: status == CONFIG_PRESENT_LUAU,
                });
            }
        }
        found.reverse();
        Ok(found)
    }

    /// Looks for the file with the aliases of this folder, and reads it if there is exactly one. The library
    /// only asks for it on the way up from a script, so the folder is always one of [`Files`].
    pub(super) fn read_configuration(&mut self) -> ConfigStatus {
        let (status, file) = configuration_of(|name| self.file_at(self.path.join(name)));
        if let Some(file) = file {
            self.configuration = self.files.read(&file.real_path).ok();
        }
        status
    }

    pub(super) fn configuration(&self) -> Option<&[u8]> {
        self.configuration.as_deref()
    }

    /// For when the library has it.
    pub(super) fn drop_configuration(&mut self) {
        self.configuration = None;
    }
}

/// The one configuration that a folder has, if any, from what looks for a file in that folder.
fn configuration_of(find_file: impl Fn(&str) -> Option<File>) -> (ConfigStatus, Option<File>) {
    match (find_file(JSON_CONFIGURATION), find_file(LUAU_CONFIGURATION)) {
        (Some(_), Some(_)) => (CONFIG_AMBIGUOUS, None),
        (Some(json), None) => (CONFIG_PRESENT_JSON, Some(json)),
        (None, Some(luau)) => (CONFIG_PRESENT_LUAU, Some(luau)),
        (None, None) => (CONFIG_ABSENT, None),
    }
}

/// `shop/pears` for `./shop/plums/../pears`. As for Luau and Lute, it does not matter where a link leads before a `..`.
fn without_detours(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if result.file_name().is_some() => {
                result.pop();
            }
            part => result.push(part),
        }
    }
    result
}

/// A path from [`Files::locate`] or [`Files::alias`] in the only form that names can be added to and taken away
/// from: without a separator at the end. `None` if it has a `..`, or a part that is no name by itself.
fn from_host(path: &Path) -> Option<PathBuf> {
    let can_stay = |part| match part {
        Component::Normal(name) => is_name_alone(name),
        Component::ParentDir => false,
        Component::Prefix(_) | Component::RootDir | Component::CurDir => true,
    };
    let can_all_stay = path.components().all(can_stay);
    can_all_stay.then(|| path.components().collect())
}

/// On Windows, `sub/C:pears` has a name that alone would lead to another drive.
fn is_name_alone(name: &OsStr) -> bool {
    Path::new(name).components().eq([Component::Normal(name)])
}

/// Unlike `Path::with_extension`, this keeps every dot that the path has.
fn with_suffix(path: &Path, suffix: impl AsRef<OsStr>) -> PathBuf {
    let mut path = OsString::from(path);
    path.push(".");
    path.push(suffix);
    path.into()
}

/// The path that a text of Luau's library is, which has the bytes of `OsStr::as_encoded_bytes`. `None` if no path on
/// this system has these bytes.
#[cfg(unix)]
pub(super) fn path_of(text: &CStr) -> Option<Cow<'_, Path>> {
    use std::os::unix::ffi::OsStrExt;

    Some(Path::new(OsStr::from_bytes(text.to_bytes())).into())
}

/// On Windows these bytes are WTF-8: UTF-8, but a name can also have one half of a pair in UTF-16, which then has
/// three bytes, as if it were a letter. Of Rust's own functions only `OsStr::from_encoded_bytes_unchecked` reads
/// that, which is `unsafe` and trusts the bytes.
#[cfg(windows)]
pub(super) fn path_of(text: &CStr) -> Option<Cow<'_, Path>> {
    use std::os::windows::ffi::OsStringExt;

    if let Ok(text) = text.to_str() {
        return Some(Path::new(text).into());
    }
    let mut units = Vec::new();
    let mut bytes = text.to_bytes();
    while let Err(error) = str::from_utf8(bytes) {
        let (letters, rest) = bytes.split_at(error.valid_up_to());
        units.extend(str::from_utf8(letters).ok()?.encode_utf16());
        let [0xed, middle @ 0xa0..=0xbf, last @ 0x80..=0xbf, rest @ ..] = rest else {
            return None;
        };
        units.push(0xd000 | u16::from(middle & 0x3f) << 6 | u16::from(last & 0x3f));
        bytes = rest;
    }
    units.extend(str::from_utf8(bytes).ok()?.encode_utf16());
    let path = OsString::from_wide(&units);
    // Two halves behind each other are one letter now, which has other bytes.
    let is_same = path.as_encoded_bytes() == text.to_bytes();
    is_same.then(|| PathBuf::from(path).into())
}
