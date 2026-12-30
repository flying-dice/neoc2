//! The way from one module to another. This has no `unsafe`, and does not call Luau.

use std::{
    borrow::Cow,
    ffi::{CStr, OsStr, OsString},
    path::{Component, Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use luau_sys::{
    CONFIG_ABSENT, CONFIG_AMBIGUOUS, CONFIG_PRESENT_JSON, CONFIG_PRESENT_LUAU, ConfigStatus,
    NAVIGATE_AMBIGUOUS, NAVIGATE_NOT_FOUND, NAVIGATE_SUCCESS, NavigateResult,
};

use super::{
    Files, Module, NativeLibrary,
    module_path::{self, ModulePath},
    relative_path::RelativePath,
};
use crate::{
    native::{NativeModule, NativeOffer},
    permissions::Permissions,
};

const SUFFIXES: [&str; 2] = ["luau", "lua"];
/// A folder with this file is a module itself: `/shop/init.luau` is the module `/shop`.
const INIT: &str = "init";
/// Those of Lute's library.
const LIBRARY_ALIASES: [&str; 3] = ["std", "lute", "batteries"];
/// The two kinds of file with the aliases of a folder.
const JSON_CONFIGURATION: &str = ".luaurc";
const LUAU_CONFIGURATION: &str = ".config.luau";

/// The module that Luau's library is looking at on its way through the files.
pub(crate) struct Navigator {
    files: Box<dyn Files>,
    modules: &'static [Module],
    permissions: Rc<dyn Permissions>,
    has_bare_packages: bool,
    /// Its path, without the suffix of its file.
    path: PathBuf,
    /// The same path as errors show it, from where relative paths start, such as `./pears` or `../pears`. `None` if they show the whole one. As in Lute, that
    /// is so if the way here started with a whole path, or went over one in a configuration.
    relative: Option<RelativePath>,
    /// Configurations outside of this folder are not for the script that the way started at.
    outermost_configuration_folder: Option<PathBuf>,
    place: Place,
    found: Found,
    /// The module that `resolveModule` or `typeofModule` is at, which of the fields above only uses `files` and
    /// `outermost_configuration_folder`.
    resolved: Option<ModulePath>,
    /// How many aliases the running `require` or `resolveModule`, or one `require` for `typeofModule`, has followed.
    followed_aliases: usize,
    /// What is in the configuration that `read_configuration` found, until the library has it. `None` if it
    /// cannot be read.
    configuration: Option<Vec<u8>>,
    /// When the script that called `resolveModule` or `typeofModule` must end.
    deadline: Option<Instant>,
}

/// What a link to a file is.
#[derive(Clone, Copy, PartialEq)]
enum Links {
    Followed,
    /// For Lute's `resolveModule`.
    Missing,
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
    Rust {
        name: &'static CStr,
        layers: Vec<&'static Module>,
    },
    File(Vec<u8>),
}

impl Navigator {
    pub(crate) fn new(
        files: Box<dyn Files>,
        modules: &'static [Module],
        permissions: Rc<dyn Permissions>,
    ) -> Self {
        Self {
            has_bare_packages: files.has_bare_packages(),
            files,
            modules,
            permissions,
            path: PathBuf::new(),
            relative: None,
            outermost_configuration_folder: None,
            place: Place::Files,
            found: Found::Nothing,
            resolved: None,
            followed_aliases: 0,
            configuration: None,
            deadline: None,
        }
    }

    pub(super) fn has_bare_packages(&self) -> bool {
        self.has_bare_packages
    }

    pub(super) fn set_deadline(&mut self, deadline: Option<Instant>) {
        self.deadline = deadline;
    }

    pub(super) fn time_left(&self) -> Option<Duration> {
        Some(self.deadline?.saturating_duration_since(Instant::now()))
    }

    pub(super) fn module_for_input(&self) -> Option<&'static str> {
        self.files.module_for_input()
    }

    pub(super) fn input(&self) -> Option<Vec<u8>> {
        self.files.read_input().ok()
    }

    /// Starts to resolve a module for Lute's `resolveModule`, from the script with this name. As in Lute the script must be there, and a folder will do.
    pub(super) fn start_to_resolve(&mut self, name: &Path) -> NavigateResult {
        self.followed_aliases = 0;
        let file = self.locate_to_resolve(name);
        self.outermost_configuration_folder = file.as_ref().and_then(|file| {
            if self.files.is_directory(file) {
                // Then it is the module `init.luau` in there, which the folder itself can limit.
                let init = file.join(INIT).with_extension(SUFFIXES[0]);
                self.files.outermost_configuration_folder(&init)
            } else {
                self.files.outermost_configuration_folder(file)
            }
        });
        self.resolved = file.and_then(|file| self.module_to_resolve(&file, name));
        if self.resolved.is_some() {
            NAVIGATE_SUCCESS
        } else {
            NAVIGATE_NOT_FOUND
        }
    }

    /// As [`Self::start_to_resolve`], for Lute's `typeofModule`, which also knows the modules of Lute's library. As in Lute, a script
    /// `standard.luau` is taken for one of those, and is not there.
    pub(super) fn start_to_find_types(&mut self, name: &Path) -> NavigateResult {
        self.followed_aliases = 0;
        let bytes = name.as_os_str().as_encoded_bytes();
        for alias in LIBRARY_ALIASES {
            let Some(rest) = bytes.strip_prefix(alias.as_bytes()) else {
                continue;
            };
            // Only behind `@std` can there be any other byte.
            let is_known = rest.is_empty() || alias == "std" || rest[0] == b'/';
            let path = rest.get(1..).unwrap_or_default();
            return self.go_to_library(alias, is_known.then_some(path));
        }
        // One at the start is only a root on Windows.
        let is_relative = cfg!(unix) && bytes.starts_with(b"\\");
        let start: &[u8] = if is_relative { b"." } else { b"" };
        let mut name = [start, bytes].concat();
        name.iter_mut()
            .filter(|byte| **byte == b'\\')
            .for_each(|byte| *byte = b'/');
        path_from_bytes(&name).map_or(NAVIGATE_NOT_FOUND, |name| self.start_to_resolve(&name))
    }

    /// Of all aliases, only these come before what a configuration says. The library alone has the batteries.
    pub(super) fn go_to_alias_with_types(&mut self, name: &str) -> NavigateResult {
        let is_in_library = self
            .resolved
            .as_ref()
            .is_some_and(ModulePath::is_in_library);
        if !LIBRARY_ALIASES.contains(&name) || name == "batteries" && !is_in_library {
            return NAVIGATE_NOT_FOUND;
        }
        self.go_to_library(name, Some(b""))
    }

    fn go_to_library(&mut self, alias: &str, path: Option<&[u8]>) -> NavigateResult {
        let module =
            path.and_then(|path| ModulePath::in_library(&*self.files, &format!("@{alias}"), path));
        if module.is_none() {
            return NAVIGATE_NOT_FOUND;
        }
        self.resolved = module;
        NAVIGATE_SUCCESS
    }

    /// The source of the module that `typeofModule` has found.
    pub(super) fn resolved_source(&self) -> Option<Cow<'static, [u8]>> {
        let module = self.resolved.as_ref()?;
        if module.is_in_library() {
            return Some(module.library_source(&*self.files)?.as_bytes().into());
        }
        let file = module.file(&*self.files);
        self.read_as_written(&path_from_bytes(&file)?)
            .map(Cow::from)
    }

    /// The file with this path from a script, which can be of anything.
    pub(super) fn read_as_written(&self, path: &Path) -> Option<Vec<u8>> {
        self.files.read_as_written(path).ok()
    }

    pub(super) fn is_file_as_written(&self, path: &Path) -> bool {
        self.files.is_file_as_written(path)
    }

    /// Goes to the path of an alias in a configuration, as [`Self::go_to_configured`] does for `require`. Lute takes a `\` for a `/` on every system.
    pub(super) fn go_to_configured_to_resolve(&mut self, path: &Path) -> NavigateResult {
        let bytes = path.as_os_str().as_encoded_bytes();
        let below_home = match bytes {
            b"~" => Some(&b""[..]),
            [b'~', separator, rest @ ..] if module_path::is_separator(separator) => Some(rest),
            _ => None,
        };
        if below_home.is_none() && !path.has_root() {
            return self.while_resolving(|module, files| module.go_along(files, bytes));
        }
        // On Windows the host knows both kinds, and `\\?\` needs its own.
        let with_slashes = |path: &[u8]| {
            let mut path = path.to_vec();
            path.iter_mut()
                .filter(|byte| **byte == b'\\')
                .for_each(|byte| *byte = b'/');
            path
        };
        let changed = match below_home {
            Some(rest) => Some([b"~/", &with_slashes(rest)[..]].concat()),
            None => cfg!(unix).then(|| with_slashes(bytes)),
        };
        let path = match &changed {
            Some(path) => path_from_bytes(path),
            None => Some(path.into()),
        };
        let located = path.and_then(|path| Some((self.locate_to_resolve(&path)?, path)));
        match located.and_then(|(file, path)| self.module_to_resolve(&file, &path)) {
            Some(module) => {
                self.resolved = Some(module);
                NAVIGATE_SUCCESS
            }
            None => NAVIGATE_NOT_FOUND,
        }
    }

    /// The file with this path from a script. As in Lute, a `..` takes away the name before it, whatever is there.
    fn locate_to_resolve(&self, written: &Path) -> Option<PathBuf> {
        // Then it does not start with `@std` or `~` once a `..` has taken away what is before that.
        // On Windows, one that starts with a `/` is on the current drive, which is not always the one where neoc has started.
        let is_relative = !written.is_absolute() && !written.starts_with("~");
        let mut path = if is_relative {
            self.files.current_directory()?
        } else {
            PathBuf::new()
        };
        for part in written.components() {
            let is_name_before =
                matches!(path.components().next_back(), Some(Component::Normal(_)));
            // The home folder is not the name `~`.
            if part == Component::ParentDir && is_name_before && path != Path::new("~") {
                path.pop();
            } else if part != Component::ParentDir || !path.has_root() {
                path.push(part);
            }
        }
        self.locate(&path)
    }

    /// Asks the module that `resolveModule` is at.
    pub(super) fn while_resolving(
        &mut self,
        ask: impl FnOnce(&mut ModulePath, &dyn Files) -> NavigateResult,
    ) -> NavigateResult {
        let module = self.resolved.as_mut();
        module.map_or(NAVIGATE_NOT_FOUND, |module| ask(module, &*self.files))
    }

    /// The path of the module that `resolveModule` has found. `None` if a text of C cannot have it, because it has a zero byte.
    pub(super) fn resolved_file(&self) -> Option<Vec<u8>> {
        let path = self.resolved.as_ref()?.file(&*self.files);
        (!path.contains(&0)).then_some(path)
    }

    /// As [`Self::read_configuration`], for the module that `resolveModule` is at.
    pub(super) fn read_configuration_to_resolve(&mut self) -> ConfigStatus {
        let Some(module) = &self.resolved else {
            return CONFIG_ABSENT;
        };
        if module.is_in_library() {
            return CONFIG_ABSENT;
        }
        let mut folder = module.configuration_folder(&*self.files);
        // An empty one is where the relative paths of the host start.
        if !folder.is_empty() || module.has_root() {
            folder.push(b'/');
        }
        match path_from_bytes(&folder) {
            Some(folder) => self.read_configuration_in(&folder, Links::Missing),
            None => CONFIG_ABSENT,
        }
    }

    /// The module or folder of this file by Lute's rules, or nothing. A script has written its path as `written`.
    fn module_to_resolve(&self, file: &Path, written: &Path) -> Option<ModulePath> {
        let is_drive_left_out = cfg!(windows) && written.has_root() && !written.is_absolute();
        ModulePath::new(&*self.files, file, is_drive_left_out)
    }

    pub(super) fn start_at_script(&mut self, name: &Path) -> NavigateResult {
        let Some(file) = self.locate(name) else {
            return NAVIGATE_NOT_FOUND;
        };
        self.outermost_configuration_folder = self.files.outermost_configuration_folder(&file);
        // Not looked for. Only `require("@self")` asks for the file of the script itself, which has no
        // result yet, so that is an error.
        let relative = RelativePath::of_name(name);
        let (module, relative) = match self.module_path(&file) {
            Some(folder) if self.folder_of_init(&file).is_some() => {
                (folder, relative.map(|path| path.folder_of_file()))
            }
            Some(module) => {
                let suffix = file.as_os_str().len() - module.as_os_str().len();
                (module, relative.map(|path| path.without_suffix(suffix)))
            }
            None => (file, relative),
        };
        self.arrive(module, relative, Place::Files, Found::Nothing);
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

    fn go_to(
        &mut self,
        path: PathBuf,
        relative: Option<RelativePath>,
        place: Place,
    ) -> NavigateResult {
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
        self.arrive(path, relative, place, found);
        result
    }

    fn arrive(
        &mut self,
        path: PathBuf,
        relative: Option<RelativePath>,
        place: Place,
        found: Found,
    ) {
        self.path = path;
        self.relative = relative;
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
            return self.go_to(path, None, Place::Files);
        };
        if self.is_luau_configuration(&path) {
            return NAVIGATE_NOT_FOUND;
        }
        // The path names this file, so another one with the same name and the other suffix does not matter.
        self.arrive(module, None, Place::Files, Found::File(file));
        NAVIGATE_SUCCESS
    }

    /// Counts one more alias for the running `require` or `resolveModule`, and says how many that are now.
    pub(super) fn count_alias(&mut self) -> usize {
        self.followed_aliases += 1;
        self.followed_aliases
    }

    /// Goes to what the program itself has behind this alias, if anything.
    pub(super) fn go_to_alias(&mut self, name: &str) -> NavigateResult {
        // The library passes the name as it is written if another alias names it.
        let name = &name.to_ascii_lowercase();
        let rust_path = PathBuf::from(format!("@{name}"));
        if self.is_rust_folder(&rust_path) {
            return self.go_to(rust_path, None, Place::Rust);
        }
        let path = self.files.alias(name, &self.path);
        match path.and_then(|path| from_host(&path)) {
            Some(path) => self.go_to(path, None, Place::Files),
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
        let relative = self.relative.as_ref().map(RelativePath::parent);
        match self.go_to(parent, relative, self.place) {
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
        let relative = self.relative.as_ref().map(|path| path.join(name));
        self.go_to(path, relative, self.place)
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
        self.tagged_name(|file| self.name(file))
    }

    fn name(&self, file: &File) -> PathBuf {
        let relative = self.relative.as_ref().and_then(|relative| {
            // Such as `.luau`, or `/init.luau` for a folder.
            let file = file.path.as_os_str().as_encoded_bytes();
            let suffix = file.strip_prefix(self.path.as_os_str().as_encoded_bytes())?;
            Some(path_from_bytes(&relative.with_suffix(suffix))?.into_owned())
        });
        relative.unwrap_or_else(|| self.files.name(&file.path))
    }

    /// What tells the module from all others.
    pub(super) fn cache_key(&self) -> Option<Vec<u8>> {
        self.tagged_name(|file| file.real_path.clone())
    }

    /// The name of the module behind a sign: `@` for a file, and `=` for a Rust module. `None` for a path with a
    /// zero byte, where Luau's library would cut it. No disk has one, but another host could.
    fn tagged_name(&self, name_of: impl FnOnce(&File) -> PathBuf) -> Option<Vec<u8>> {
        let name = match &self.found {
            Found::File(file) => [b"@", name_of(file).as_os_str().as_encoded_bytes()].concat(),
            Found::Rust(module) => [b"=", module.name.to_bytes()].concat(),
            Found::Nothing | Found::Folder | Found::Several => return None,
        };
        (!name.contains(&0)).then_some(name)
    }

    pub(super) fn is_module_present(&self) -> bool {
        matches!(self.found, Found::File(_) | Found::Rust(_))
    }

    /// What to load for the module that was found, or why it cannot be loaded.
    pub(super) fn source(&self) -> Result<ModuleSource, String> {
        match &self.found {
            Found::Rust(found) => Ok(ModuleSource::Rust {
                name: found.name,
                layers: self.modules_named(found.name),
            }),
            Found::File(file @ File { path, real_path }) => {
                let source = self.files.read(real_path);
                let source = source
                    .map_err(|error| format!("could not read '{}': {error}", path.display()))?;
                self.files.note_source(&self.name(file), &source);
                Ok(ModuleSource::File(source))
            }
            Found::Nothing | Found::Folder | Found::Several => Err("no module".to_owned()),
        }
    }

    /// The library that takes the place of the file that was found.
    pub(super) fn native_library(&self) -> Result<Option<NativeLibrary>, String> {
        let Found::File(file) = &self.found else {
            return Ok(None);
        };
        let library = self.files.native_library(&file.real_path);
        library.map_err(|error| could_not_load(&self.name(file), &error))
    }

    /// Only for a library that scripts are allowed to load. Fails if its package needs what this program does not have, or if it
    /// wants a function of neoc that is not in `offers`.
    pub(super) fn load_native(
        &self,
        library: &NativeLibrary,
        offers: &[NativeOffer],
    ) -> Result<NativeModule, String> {
        // Before the library is opened, which runs code of it.
        let needs = self.files.native_needs(&library.path);
        let module = needs
            .and_then(|needs| NativeOffer::expect_met(offers, &needs))
            .and_then(|()| self.files.load_native(&library.path));
        let module = module.and_then(|module| module.expect_offered(offers).map(|()| module));
        module.map_err(|error| {
            let name = match &self.found {
                Found::File(file) => self.name(file),
                _ => self.files.name(&library.path),
            };
            could_not_load(&name, &error)
        })
    }

    fn modules_named(&self, name: &CStr) -> Vec<&'static Module> {
        let modules = self.modules.iter();
        modules.filter(|module| module.name == name).collect()
    }

    pub(super) fn permissions(&self) -> Rc<dyn Permissions> {
        Rc::clone(&self.permissions)
    }

    /// The module that scripts must be allowed before they get the file that was found.
    pub(super) fn module_to_allow(&self) -> Option<String> {
        match &self.found {
            Found::File(file) => self.files.module_to_allow(&file.real_path),
            _ => None,
        }
    }

    /// Looks for the file with the aliases of this folder, and reads it if there is exactly one. The library
    /// only asks for it on the way up from a script, so the folder is always one of [`Files`].
    pub(super) fn read_configuration(&mut self) -> ConfigStatus {
        let folder = self.path.clone();
        self.read_configuration_in(&folder, Links::Followed)
    }

    fn read_configuration_in(&mut self, folder: &Path, links: Links) -> ConfigStatus {
        let outermost = self.outermost_configuration_folder.as_deref();
        if outermost.is_some_and(|outermost| !folder.starts_with(outermost)) {
            return CONFIG_ABSENT;
        }
        let file = |name: &str| {
            let file = self.file_at(folder.join(name))?;
            let is_missing = links == Links::Missing && self.files.is_link(&file.path);
            (!is_missing).then_some(file)
        };
        let (status, file) = match (file(JSON_CONFIGURATION), file(LUAU_CONFIGURATION)) {
            (Some(_), Some(_)) => return CONFIG_AMBIGUOUS,
            (Some(json), None) => (CONFIG_PRESENT_JSON, json),
            (None, Some(luau)) => (CONFIG_PRESENT_LUAU, luau),
            (None, None) => return CONFIG_ABSENT,
        };
        self.configuration = self.files.read(&file.real_path).ok();
        if let Some(text) = &mut self.configuration {
            remove_line_for_unix(text);
        }
        status
    }

    pub(super) fn configuration(&self) -> Option<&[u8]> {
        self.configuration.as_deref()
    }

    pub(super) fn take_configuration(&mut self) -> Option<Vec<u8>> {
        self.configuration.take()
    }

    pub(super) fn keep_configuration(&mut self, configuration: Vec<u8>) {
        self.configuration = Some(configuration);
    }
}

/// As in Lute, a file can start with a line such as `#!/usr/bin/env lute`. The end of that line stays.
fn remove_line_for_unix(text: &mut Vec<u8>) {
    if text.len() > 2 && text.starts_with(b"#!") {
        let end = text.iter().position(|byte| *byte == b'\n');
        text.drain(..end.unwrap_or(text.len()));
    }
}

fn could_not_load(native: &Path, error: &str) -> String {
    format!(
        "could not load the native module '{}': {error}",
        native.display()
    )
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

/// The path that a text of Luau's library is.
pub(super) fn path_of(text: &CStr) -> Option<Cow<'_, Path>> {
    path_from_bytes(text.to_bytes())
}

/// The path with these bytes of `OsStr::as_encoded_bytes`. `None` if no path on
/// this system has these bytes.
#[cfg(unix)]
pub(super) fn path_from_bytes(bytes: &[u8]) -> Option<Cow<'_, Path>> {
    use std::os::unix::ffi::OsStrExt;

    Some(Path::new(OsStr::from_bytes(bytes)).into())
}

/// On Windows these bytes are WTF-8: UTF-8, but a name can also have one half of a pair in UTF-16, which then has
/// three bytes, as if it were a letter. Of Rust's own functions only `OsStr::from_encoded_bytes_unchecked` reads
/// that, which is `unsafe` and trusts the bytes.
#[cfg(windows)]
pub(super) fn path_from_bytes(whole: &[u8]) -> Option<Cow<'_, Path>> {
    use std::os::windows::ffi::OsStringExt;

    if let Ok(text) = str::from_utf8(whole) {
        return Some(Path::new(text).into());
    }
    let mut units = Vec::new();
    let mut bytes = whole;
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
    let is_same = path.as_encoded_bytes() == whole;
    is_same.then(|| PathBuf::from(path).into())
}
