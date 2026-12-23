//! `require`, on Luau's own library for it. That one knows the rules for paths and aliases. This
//! says which file belongs to which module, and runs it. What a path means is up to the host's
//! [`Files`], so nothing here takes one apart as a text.

use std::{
    ffi::{CStr, OsString, c_char, c_int, c_void},
    io,
    path::{Component, Path, PathBuf},
    ptr,
};

use luau_sys::*;

use crate::{
    integer::add_types,
    state::{abort_on_panic, raise, set_function, text_at},
    vm::{Offer, load_source},
};

const SUFFIXES: [&str; 2] = ["luau", "lua"];
/// A folder with this file is a module itself: `/shop/init.luau` is the module `/shop`.
const INIT: &str = "init";
/// The file with the aliases of a folder, if it is written in Luau.
const CONFIGURATION: &str = ".config";

/// Where [`Vm::add_require`](crate::Vm::add_require) finds the files that scripts `require`.
///
/// Every path it gets comes from [`Self::locate`] or [`Self::alias`], or is made from one of those by
/// adding names and taking them away. `require` compares paths to tell files apart, so there must be
/// one for each file.
///
/// A panic in any of these functions ends the process. `read` can return an error instead.
pub trait Files {
    /// The path of a script from its name, or of an alias in a configuration, which is absolute or starts
    /// with `~` for the home folder. Without one, that script cannot load files.
    fn locate(&self, name: &Path) -> Option<PathBuf>;

    /// The name of a file, which errors show. [`Self::locate`] must find the file by it.
    fn name(&self, file: &Path) -> PathBuf;

    /// The path of this file, or `None` if there is no such file. It differs from the one asked for only
    /// if the file can be spelled in more than one way, as in upper and lower case on Windows.
    fn file(&self, path: &Path) -> Option<PathBuf>;

    fn is_directory(&self, path: &Path) -> bool;

    fn read(&self, file: &Path) -> io::Result<Vec<u8>>;

    /// The path behind an alias, which is in lower case and without its `@`. It comes before what a
    /// `.luaurc` says. `from` is where the alias is used: the path of a script or module, without the
    /// `.luau` or `init.luau` of its file, or the folder of the `.luaurc` that names the alias.
    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf>;
}

/// Rust functions that scripts load together, as in `require("@rust/std")`.
///
/// ```
/// # use std::path::{Path, PathBuf};
/// # struct NoFiles;
/// # impl luau_vm::Files for NoFiles {
/// #     fn locate(&self, name: &Path) -> Option<PathBuf> { Some(name.into()) }
/// #     fn name(&self, file: &Path) -> PathBuf { file.into() }
/// #     fn file(&self, _: &Path) -> Option<PathBuf> { None }
/// #     fn is_directory(&self, _: &Path) -> bool { false }
/// #     fn read(&self, _: &Path) -> std::io::Result<Vec<u8>> { unreachable!() }
/// #     fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> { None }
/// # }
/// use luau_vm::{Module, Offer};
///
/// const NUMBERS: Module = Module {
///     name: c"@rust/numbers",
///     functions: || vec![Offer::new(c"double", |number: f64| number * 2.0)],
///     modules: &[],
/// };
///
/// let mut vm = luau_vm::Vm::new()?;
/// # let files = NoFiles;
/// vm.add_require(files, &[NUMBERS])?;
/// vm.run(c"@example", br#"assert(require("@rust/numbers").double(4) == 8)"#)?;
/// # Ok::<(), luau_vm::Error>(())
/// ```
pub struct Module {
    /// What a script gives to `require`, such as `@rust/std`: an `@` and at least two parts, of which
    /// the first is in lower case, as Luau's library asks for it. For a module inside another one,
    /// its name there.
    pub name: &'static CStr,
    /// Called when a script asks for the module, or for the one that it is in, so that others do not pay
    /// for it. Each [`Vm::run`](crate::Vm::run) loads its modules again, and so calls it again. A
    /// panic in it ends the process.
    pub functions: fn() -> Vec<Offer>,
    /// The modules inside this one.
    pub modules: &'static [Module],
}

/// The module that Luau's library is looking at on its way through the files.
pub(crate) struct Navigator {
    files: Box<dyn Files>,
    modules: &'static [Module],
    /// Its path, without the suffix of its file.
    path: PathBuf,
    found: Found,
    /// How many aliases the running `require` has followed.
    aliases: usize,
    /// What is in the last configuration that `read_configuration` found, or `None` if it cannot be read.
    configuration: Option<Vec<u8>>,
}

/// Luau's library calls itself for an alias that names another alias, and has no limit of its own.
const MAX_ALIASES: usize = 100;

/// What there is at the path of a module.
enum Found {
    Nothing,
    Folder,
    File(PathBuf),
    Rust(&'static Module),
    Several,
}

impl Navigator {
    pub(crate) fn new(files: Box<dyn Files>, modules: &'static [Module]) -> Self {
        Self {
            files,
            modules,
            path: PathBuf::new(),
            found: Found::Nothing,
            aliases: 0,
            configuration: None,
        }
    }

    fn start_at_script(&mut self, name: &Path) -> NavigateResult {
        let Some(file) = self.files.locate(name) else {
            return NAVIGATE_NOT_FOUND;
        };
        self.path = self.module_path(file);
        // Not looked for. Only `require("@self")` asks for the file of the script itself, which has no
        // result yet, so that is an error.
        self.found = Found::Nothing;
        self.aliases = 0;
        NAVIGATE_SUCCESS
    }

    /// The path of the module that this file is: without a suffix, and without the `init` of a folder.
    fn module_path(&self, mut file: PathBuf) -> PathBuf {
        let mut suffixes = SUFFIXES.iter();
        if suffixes.any(|suffix| self.is_also(&file, &file.with_extension(suffix))) {
            if self.is_named(&file, INIT) {
                file.pop();
            } else {
                file.set_extension("");
            }
        }
        file
    }

    /// Whether the file has this name in front of its suffix.
    fn is_named(&self, file: &Path, name: &str) -> bool {
        let suffix = file.extension().unwrap_or_default();
        self.is_also(file, &file.with_file_name(name).with_extension(suffix))
    }

    /// Whether the other path leads to this file too, as `init.luau` does to `Init.luau` on Windows.
    fn is_also(&self, file: &Path, other: &Path) -> bool {
        // On a disk that has names in any case they are the same but for that, which saves asking.
        let names = file.file_name().zip(other.file_name());
        let is_alike = names.is_some_and(|(name, other)| name.eq_ignore_ascii_case(other));
        file == other || is_alike && self.files.file(other).as_deref() == Some(file)
    }

    fn go_to(&mut self, path: PathBuf) -> NavigateResult {
        let found = self.find(&path);
        let result = match found {
            // Stays where it was, because Luau's library may go on from there.
            Found::Nothing => return NAVIGATE_NOT_FOUND,
            Found::Several => NAVIGATE_AMBIGUOUS,
            Found::Folder | Found::File(_) | Found::Rust(_) => NAVIGATE_SUCCESS,
        };
        self.found = found;
        self.path = path;
        result
    }

    /// Goes to the path of an alias in a configuration that starts with neither `.` nor `@`. As in Lute, it
    /// can start in the folder of the configuration, or with `~`. If it is absolute or starts with `~`, it can
    /// also have a suffix.
    fn go_to_configured(&mut self, path: &Path) -> NavigateResult {
        if !path.has_root() && !path.starts_with("~") {
            return self.go_to_child(path);
        }
        let Some(path) = self.files.locate(path) else {
            return NAVIGATE_NOT_FOUND;
        };
        let path = self.files.file(&path).unwrap_or(path);
        self.go_to(self.module_path(path))
    }

    /// Goes to what the program itself has behind this alias, if anything.
    fn go_to_alias(&mut self, name: &str) -> NavigateResult {
        // The library passes the name as it is written if another alias names it.
        let name = &name.to_ascii_lowercase();
        let rust_path = PathBuf::from(format!("@{name}"));
        let path = if self.is_rust_folder(&rust_path) {
            Some(rust_path)
        } else {
            self.files.alias(name, &self.path)
        };
        path.map_or(NAVIGATE_NOT_FOUND, |path| self.go_to(path))
    }

    fn is_rust_folder(&self, path: &Path) -> bool {
        self.rust_paths()
            .any(|name| name != path && name.starts_with(path))
    }

    /// Whether the path starts like the one of a Rust module, so that no file can be there.
    fn has_rust_root(&self, path: &Path) -> bool {
        let root = path.components().next();
        self.rust_paths()
            .any(|name| name.components().next() == root)
    }

    fn rust_paths(&self) -> impl Iterator<Item = &'static Path> {
        self.modules
            .iter()
            .filter_map(|module| path_of(module.name))
    }

    fn rust_module(&self, path: &Path) -> Option<&'static Module> {
        self.modules
            .iter()
            .find(|module| path_of(module.name) == Some(path))
    }

    fn go_to_parent(&mut self) -> NavigateResult {
        let parent = self.path.parent().map(Path::to_owned);
        // Nothing is around the first name of a path that does not start at a root.
        let Some(parent) = parent.filter(|parent| !parent.as_os_str().is_empty()) else {
            return NAVIGATE_NOT_FOUND;
        };
        match self.go_to(parent) {
            // On the way up it does not matter which file a folder has for itself.
            NAVIGATE_AMBIGUOUS => NAVIGATE_SUCCESS,
            result => result,
        }
    }

    fn go_to_child(&mut self, name: &Path) -> NavigateResult {
        let mut path = self.path.clone();
        // It is more than one name if an alias on Windows has a `\` in it.
        for part in name.components() {
            match part {
                Component::Normal(name) => path.push(name),
                Component::CurDir => {}
                Component::ParentDir => {
                    path.pop();
                }
                Component::Prefix(_) | Component::RootDir => return NAVIGATE_NOT_FOUND,
            }
        }
        self.go_to(path)
    }

    fn find(&self, path: &Path) -> Found {
        if let Some(module) = self.rust_module(path) {
            return Found::Rust(module);
        }
        if self.is_rust_folder(path) {
            return Found::Folder;
        }
        if self.has_rust_root(path) {
            return Found::Nothing;
        }

        let is_folder = self.files.is_directory(path);
        let mut files = Vec::new();
        // A root has no name, and so no file next to it.
        if path.file_name().is_some() {
            files = self.with_suffixes(path);
            // These two belong to their folder, and are no modules of their own.
            files.retain(|file| !self.is_named(file, INIT) && !self.is_named(file, CONFIGURATION));
        }
        if is_folder {
            if !files.is_empty() {
                return Found::Several;
            }
            files = self.with_suffixes(&path.join(INIT));
        }
        match (files.pop(), files.is_empty()) {
            (Some(file), true) => Found::File(file),
            (Some(_), false) => Found::Several,
            (None, _) if is_folder => Found::Folder,
            (None, _) => Found::Nothing,
        }
    }

    /// The files that there are for this path without a suffix.
    fn with_suffixes(&self, path: &Path) -> Vec<PathBuf> {
        let files = SUFFIXES.iter().filter_map(|suffix| {
            let mut path = OsString::from(path);
            path.push(".");
            path.push(suffix);
            self.files.file(Path::new(&path))
        });
        files.collect()
    }

    /// How errors show the module. For a file it is also how `start_at_script` gets it back.
    fn chunk_name(&self) -> Option<Vec<u8>> {
        self.with_kind(|file| self.files.name(file))
    }

    /// What tells the module from all others.
    fn cache_key(&self) -> Option<Vec<u8>> {
        self.with_kind(Path::to_owned)
    }

    /// The first sign keeps files and Rust modules apart, whatever their names are.
    fn with_kind(&self, name_of: impl FnOnce(&Path) -> PathBuf) -> Option<Vec<u8>> {
        match &self.found {
            Found::File(file) => {
                Some([b"@", name_of(file).as_os_str().as_encoded_bytes()].concat())
            }
            Found::Rust(module) => Some([b"=", module.name.to_bytes()].concat()),
            Found::Nothing | Found::Folder | Found::Several => None,
        }
    }

    /// Looks for the file with the aliases of this folder, and reads it if there is exactly one.
    fn read_configuration(&mut self) -> ConfigStatus {
        let file = |name: &str| self.files.file(&self.path.join(name));
        let luau = file(&format!("{CONFIGURATION}.luau"));
        let (status, path) = match (file(".luaurc"), luau) {
            (Some(_), Some(_)) => return CONFIG_AMBIGUOUS,
            (Some(json), None) => (CONFIG_PRESENT_JSON, json),
            (None, Some(luau)) => (CONFIG_PRESENT_LUAU, luau),
            (None, None) => return CONFIG_ABSENT,
        };
        self.configuration = self.files.read(&path).ok();
        status
    }
}

/// The path that a text of Luau's library is. On Windows `None` if it is not UTF-8.
#[cfg(unix)]
fn path_of(text: &CStr) -> Option<&Path> {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    Some(Path::new(OsStr::from_bytes(text.to_bytes())))
}

#[cfg(not(unix))]
fn path_of(text: &CStr) -> Option<&Path> {
    text.to_str().ok().map(Path::new)
}

/// Pushes a `require` that looks for files with the navigator.
///
/// # Safety
/// `l` must be running a protected call, and the navigator must live as long as the VM.
pub(crate) unsafe fn push_require(l: *mut lua_State, navigator: *mut Navigator) {
    // SAFETY: as above. `configure` fills in what the functions below need.
    unsafe { luarequire_pushrequire(l, configure, navigator.cast()) };
}

/// # Safety
/// Only for Luau, which passes a configuration to fill in.
unsafe extern "C-unwind" fn configure(configuration: *mut luarequire_Configuration) {
    // SAFETY: as above.
    unsafe {
        ptr::write(
            configuration,
            luarequire_Configuration {
                is_require_allowed: Some(is_require_allowed),
                reset: Some(reset),
                jump_to_alias: Some(jump_to_alias),
                to_alias_override: Some(to_alias_override),
                to_alias_fallback: None,
                to_parent: Some(to_parent),
                to_child: Some(to_child),
                is_module_present: Some(is_module_present),
                get_chunkname: Some(get_chunkname),
                // `load` asks the navigator, and not for this.
                get_loadname: Some(get_cache_key),
                get_cache_key: Some(get_cache_key),
                get_config_status: Some(get_config_status),
                get_alias: None,
                get_config: Some(get_config),
                get_luau_config_timeout: None,
                load: Some(load),
            },
        );
    }
}

// Luau's library calls everything from here on, with the navigator as the context and with texts
// that end with a zero. None of it but `load` runs a script, so none but `load` is running twice.

/// # Safety
/// `context` must come from `push_require`, and nothing else may be using the navigator.
unsafe fn with_navigator<R>(context: *mut c_void, ask: impl FnOnce(&mut Navigator) -> R) -> R {
    // SAFETY: as above.
    abort_on_panic(|| ask(unsafe { &mut *context.cast::<Navigator>() }))
}

/// Only files have a place from where to look. Their names start with `@`.
unsafe extern "C-unwind" fn is_require_allowed(
    l: *mut lua_State,
    _: *mut c_void,
    script: *const c_char,
) -> bool {
    // SAFETY: called by Luau's library, with the path as the only value of `l`. The library does not promise
    // where it is, so this looks at its type first.
    unsafe {
        // The library reads the path up to a zero byte, which could name another module. It does the
        // same to an alias in a configuration, but there it has cut the path before it asks anything.
        if lua_type(l, 1) == LUA_TSTRING && text_at(l, 1).contains('\0') {
            raise(l, "the path of a module cannot have a zero byte");
        }
        script_name(script).is_some()
    }
}

/// What is behind the `@` of the script of a file.
///
/// # Safety
/// `script` must end with a zero, and must stay as it is while the result is in use.
unsafe fn script_name<'a>(script: *const c_char) -> Option<&'a Path> {
    // SAFETY: as above. What is behind the first byte ends with the same zero.
    unsafe {
        let is_file = script.cast::<u8>().read() == b'@';
        is_file.then(|| path_of(CStr::from_ptr(script.add(1))))?
    }
}

unsafe extern "C-unwind" fn reset(
    _: *mut lua_State,
    context: *mut c_void,
    script: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Some(name) = script_name(script) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| navigator.start_at_script(name))
    }
}

unsafe extern "C-unwind" fn jump_to_alias(
    _: *mut lua_State,
    context: *mut c_void,
    path: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Some(path) = path_of(CStr::from_ptr(path)) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| navigator.go_to_configured(path))
    }
}

/// Luau's library asks this first for every alias, also for one that another alias names.
unsafe extern "C-unwind" fn to_alias_override(
    l: *mut lua_State,
    context: *mut c_void,
    name: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Ok(name) = CStr::from_ptr(name).to_str() else {
            return NAVIGATE_NOT_FOUND;
        };
        let count = with_navigator(context, |navigator| {
            navigator.aliases += 1;
            navigator.aliases
        });
        if count > MAX_ALIASES {
            raise(l, "too many aliases that name another alias");
        }
        with_navigator(context, |navigator| navigator.go_to_alias(name))
    }
}

unsafe extern "C-unwind" fn to_parent(_: *mut lua_State, context: *mut c_void) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, Navigator::go_to_parent) }
}

unsafe extern "C-unwind" fn to_child(
    _: *mut lua_State,
    context: *mut c_void,
    name: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Some(name) = path_of(CStr::from_ptr(name)) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| navigator.go_to_child(name))
    }
}

unsafe extern "C-unwind" fn is_module_present(_: *mut lua_State, context: *mut c_void) -> bool {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, |navigator| navigator.cache_key().is_some()) }
}

unsafe extern "C-unwind" fn get_chunkname(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let name = with_navigator(context, |navigator| navigator.chunk_name());
        write(name.as_deref(), buffer, buffer_size, size)
    }
}

unsafe extern "C-unwind" fn get_cache_key(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let key = with_navigator(context, |navigator| navigator.cache_key());
        write(key.as_deref(), buffer, buffer_size, size)
    }
}

unsafe extern "C-unwind" fn get_config_status(
    _: *mut lua_State,
    context: *mut c_void,
) -> ConfigStatus {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, |navigator| navigator.read_configuration()) }
}

unsafe extern "C-unwind" fn get_config(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe {
        with_navigator(context, |navigator| {
            let content = navigator.configuration.as_deref();
            write(content, buffer, buffer_size, size)
        })
    }
}

/// Luau's library asks again with a larger buffer if this one is too small.
///
/// # Safety
/// `buffer` must have room for `buffer_size` bytes, and `size` for one number.
unsafe fn write(
    bytes: Option<&[u8]>,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    let Some(bytes) = bytes else {
        return WRITE_FAILURE;
    };
    // SAFETY: as above, and the bytes are only copied if they fit.
    unsafe {
        size.write(bytes.len());
        if bytes.len() > buffer_size {
            return WRITE_BUFFER_TOO_SMALL;
        }
        buffer.copy_from_nonoverlapping(bytes.as_ptr().cast(), bytes.len());
    }
    WRITE_SUCCESS
}

/// What `load` needs of a module, without the navigator.
enum Loaded {
    Rust(&'static Module),
    Source(Vec<u8>),
}

/// Leaves the module on top of `l`: its Rust functions, or what its file returns.
unsafe extern "C-unwind" fn load(
    l: *mut lua_State,
    context: *mut c_void,
    _required: *const c_char,
    chunk_name: *const c_char,
    _load_name: *const c_char,
) -> c_int {
    // SAFETY: called by Luau's library, in a call with room for the few values pushed here. The
    // navigator is free again before the file runs, and may use `require` itself.
    unsafe {
        // The library found this module just before, and has gone nowhere since.
        let source = with_navigator(context, |navigator| match &navigator.found {
            Found::Rust(module) => Ok(Loaded::Rust(module)),
            Found::File(file) => {
                let source = navigator.files.read(file).map(Loaded::Source);
                // The error is not ours. A panic in its text must not get past `with_navigator`.
                source.map_err(|error| format!("could not read '{}': {error}", file.display()))
            }
            Found::Nothing | Found::Folder | Found::Several => Err("no module".to_owned()),
        });
        match source {
            Ok(Loaded::Rust(module)) => push_module(l, module),
            Ok(Loaded::Source(source)) => {
                abort_on_panic(|| run_file(l, CStr::from_ptr(chunk_name), &source));
            }
            Err(message) => raise(l, &message),
        }
    }
    1
}

/// Runs the source in a state with globals of its own, and leaves its result on top of `l`.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
unsafe fn run_file(l: *mut lua_State, chunk_name: &CStr, source: &[u8]) {
    // SAFETY: as above. The stack of `l` keeps `state` alive. A failed run leaves its error on top
    // of `state`, whatever kind of value that is.
    unsafe {
        // Made from the main state, so that it does not get the globals of `l`.
        let main = lua_mainthread(l);
        let state = lua_newthread(main);
        lua_xmove(main, l, 1);
        luaL_sandboxthread(state);

        if load_source(state, chunk_name, source) {
            // The line in front of the error is the one of the `require`, so this names the module.
            let refuse = |problem: &str| -> ! {
                let name = chunk_name.to_string_lossy();
                let name = name.strip_prefix('@').unwrap_or(&name);
                raise(l, &format!("{name}: {problem}"))
            };
            match lua_resume(state, l, 0) {
                LUA_OK if lua_gettop(state) == 1 => {
                    lua_xmove(state, l, 1);
                    lua_remove(l, -2);
                    return;
                }
                LUA_OK => refuse("module must return a single value"),
                LUA_YIELD => refuse("module can not yield"),
                _ => {}
            }
        }
        lua_xmove(state, l, 1);
        lua_error(l)
    }
}

/// # Safety
/// `l` must be running a protected call.
unsafe fn push_module(l: *mut lua_State, module: &Module) {
    let functions = abort_on_panic(module.functions);
    // SAFETY: as above. Luau copies the names. Each level leaves its table on the stack.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules inside modules".as_ptr());
        if functions.iter().any(|offer| offer.needs_integer_types) {
            add_types(l);
        }
        lua_createtable(l, 0, functions.len().try_into().unwrap_or(0));
        for offer in functions {
            set_function(l, -2, offer.name, offer.function);
        }
        for inner in module.modules {
            push_module(l, inner);
            lua_setfield(l, -2, inner.name.as_ptr());
        }
        lua_setreadonly(l, -1, 1);
    }
}
