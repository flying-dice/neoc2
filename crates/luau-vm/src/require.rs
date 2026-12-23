//! `require`, on Luau's own library for it. That one knows the rules for paths and aliases. This
//! says which file belongs to which module, and runs it.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    io, ptr,
};

use luau_sys::*;

use crate::{
    integer::add_types,
    state::{abort_on_panic, raise, set_function, text_at},
    vm::{Offer, load_source},
};

const SUFFIXES: [&str; 2] = [".luau", ".lua"];
/// What is behind a folder in the path of the file that it has for itself, without the suffix.
const OWN_FILE: &str = "/init";
/// The same for the file with its configuration, which is no module.
const CONFIGURATION: &str = "/.config";

/// Where [`Vm::add_require`](crate::Vm::add_require) finds the files that scripts `require`.
///
/// Every path is absolute, with `/` between its parts. It starts with `/`, with a drive such as
/// `C:` or a share such as `//server/share` on Windows, or with `@` for what is not on a disk. Only
/// the root of a disk or share, such as `/`, `C:/` or `//server/share/`, ends with a `/`.
///
/// A panic in any of these functions ends the process. `read` can return an error instead.
pub trait Files {
    /// Where paths start that are not absolute, such as the name of a script. Never changes. Without
    /// one, a script with such a name cannot load files.
    fn current_directory(&self) -> Option<&str>;

    fn is_file(&self, path: &str) -> bool;

    fn is_directory(&self, path: &str) -> bool;

    fn read(&self, path: &str) -> io::Result<Vec<u8>>;

    /// The path behind an alias, which is in lower case and without its `@`. It comes before what a
    /// `.luaurc` says. `from` is where the alias is used: the path of a script or module, without the
    /// `.luau` or `/init.luau` of its file. For an alias that a `.luaurc` names, it is the folder of
    /// that file, without the `/` at the end, so nothing for `/`.
    fn alias(&self, name: &str, from: &str) -> Option<String>;

    /// The same text for paths that lead to one existing file and differ only in upper and lower case, and
    /// another text for any other path. A file is loaded once for each text. Must be written where
    /// `/Shop` and `/shop` can be the same, as on Windows.
    fn identity(&self, path: &str) -> String {
        path.to_owned()
    }
}

/// Rust functions that scripts load together, as in `require("@rust/std")`.
///
/// ```
/// # struct NoFiles;
/// # impl luau_vm::Files for NoFiles {
/// #     fn current_directory(&self) -> Option<&str> { Some("/") }
/// #     fn is_file(&self, _: &str) -> bool { false }
/// #     fn is_directory(&self, _: &str) -> bool { false }
/// #     fn read(&self, _: &str) -> std::io::Result<Vec<u8>> { unreachable!() }
/// #     fn alias(&self, _: &str, _: &str) -> Option<String> { None }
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
    /// Its path, without the suffix of its file. For the root of a disk or share also without the `/`.
    module_path: String,
    found: Found,
    /// How many aliases the running `require` has followed.
    aliases: usize,
}

/// Luau's library calls itself for an alias that names another alias, and has no limit of its own.
const MAX_ALIASES: usize = 100;

/// What a folder says about aliases, in a file of its own.
struct Configuration {
    status: ConfigStatus,
    /// Only if there is exactly one.
    path: Option<String>,
}

/// What there is at the path of a module.
enum Found {
    Nothing,
    Folder,
    File(String),
    Several,
}

impl Navigator {
    pub(crate) fn new(files: Box<dyn Files>, modules: &'static [Module]) -> Self {
        Self {
            files,
            modules,
            module_path: String::new(),
            found: Found::Nothing,
            aliases: 0,
        }
    }

    /// Without a `/` at its end, even if it is the root of a disk.
    fn current_directory(&self) -> Option<&str> {
        let directory = self.files.current_directory()?;
        Some(directory.trim_end_matches('/'))
    }

    fn start_at_script(&mut self, script: &str) -> NavigateResult {
        let Some(path) = absolute(self.current_directory(), script) else {
            return NAVIGATE_NOT_FOUND;
        };
        let without_suffix = SUFFIXES.iter().find_map(|suffix| path.strip_suffix(suffix));
        let without_suffix = without_suffix.unwrap_or(&path);
        self.module_path = match without_suffix.rsplit_once('/') {
            Some((folder, _)) if self.is_one_of(&path, &[OWN_FILE]) => folder.to_owned(),
            _ => without_suffix.to_owned(),
        };
        // Not looked for. Only `require("@self")` asks for the file of the script itself, which has no
        // result yet, so that is an error.
        self.found = Found::Nothing;
        self.aliases = 0;
        NAVIGATE_SUCCESS
    }

    fn go_to(&mut self, module_path: String) -> NavigateResult {
        let found = self.find(&module_path);
        let result = match found {
            // Stays where it was, because Luau's library may go on from there.
            Found::Nothing => return NAVIGATE_NOT_FOUND,
            Found::Several => NAVIGATE_AMBIGUOUS,
            Found::Folder | Found::File(_) => NAVIGATE_SUCCESS,
        };
        self.found = found;
        self.module_path = module_path;
        result
    }

    /// Goes to the path of an alias in a configuration, which must be absolute.
    fn go_to_configured(&mut self, path: &str) -> NavigateResult {
        let path = with_slashes(path);
        if !is_absolute(&path) {
            return NAVIGATE_NOT_FOUND;
        }
        let path = absolute(self.current_directory(), &path);
        path.map_or(NAVIGATE_NOT_FOUND, |path| self.go_to(path))
    }

    /// Goes to what the program itself has behind this alias, if anything.
    fn go_to_alias(&mut self, name: &str) -> NavigateResult {
        // The library passes the name as it is written if another alias names it.
        let name = &name.to_ascii_lowercase();
        let rust_path = format!("@{name}");
        let path = if self.is_rust_folder(&rust_path) {
            Some(rust_path)
        } else {
            let path = self.files.alias(name, &self.module_path);
            path.and_then(|path| absolute(self.current_directory(), &path))
        };
        path.map_or(NAVIGATE_NOT_FOUND, |path| self.go_to(path))
    }

    fn is_rust_folder(&self, path: &str) -> bool {
        let is_inside = |module: &Module| {
            let rest = module.name.to_bytes().strip_prefix(path.as_bytes());
            rest.is_some_and(|rest| rest.starts_with(b"/"))
        };
        self.modules.iter().any(is_inside)
    }

    fn rust_module(&self, path: &str) -> Option<&'static Module> {
        self.modules
            .iter()
            .find(|module| module.name.to_bytes() == path.as_bytes())
    }

    fn go_to_parent(&mut self) -> NavigateResult {
        let (root, inside) = split_root(&self.module_path);
        let Some((parent, _)) = inside.rsplit_once('/') else {
            return NAVIGATE_NOT_FOUND;
        };
        match self.go_to(format!("{root}{parent}")) {
            // On the way up it does not matter which file a folder has for itself.
            NAVIGATE_AMBIGUOUS => NAVIGATE_SUCCESS,
            result => result,
        }
    }

    fn go_to_child(&mut self, name: &str) -> NavigateResult {
        // The name can have a `\` in it if it comes from an alias.
        let path = absolute(None, &format!("{}/{name}", self.module_path));
        path.map_or(NAVIGATE_NOT_FOUND, |path| self.go_to(path))
    }

    fn find(&self, module_path: &str) -> Found {
        if self.rust_module(module_path).is_some() {
            return Found::File(module_path.to_owned());
        }
        if self.is_rust_folder(module_path) {
            return Found::Folder;
        }

        let is_root = !is_virtual(module_path) && split_root(module_path).1.is_empty();
        let is_folder = if is_root {
            self.files.is_directory(&format!("{module_path}/"))
        } else {
            self.files.is_directory(module_path)
        };
        let mut files = Vec::new();
        // The files that a folder has for itself and its configuration are no modules of their own, and
        // nothing is next to a root.
        if !is_root {
            files = self.with_suffixes(module_path);
            files.retain(|file| !self.is_one_of(file, &[OWN_FILE, CONFIGURATION]));
        }
        if is_folder {
            if !files.is_empty() {
                return Found::Several;
            }
            files = self.with_suffixes(&format!("{module_path}{OWN_FILE}"));
        }
        match (files.pop(), files.is_empty()) {
            (Some(file), true) => Found::File(file),
            (Some(_), false) => Found::Several,
            (None, _) if is_folder => Found::Folder,
            (None, _) => Found::Nothing,
        }
    }

    /// The files that there are for this path without a suffix.
    fn with_suffixes(&self, path: &str) -> Vec<String> {
        let paths = SUFFIXES.iter().map(|suffix| format!("{path}{suffix}"));
        paths.filter(|path| self.files.is_file(path)).collect()
    }

    /// Whether the file has one of these names, with any suffix. On some systems `INIT.luau` is a way to
    /// spell `init.luau`, and on others it is a file of its own.
    fn is_one_of(&self, file: &str, names: &[&str]) -> bool {
        let (folder, file_name) = file.split_at(file.rfind('/').unwrap_or(0));
        names
            .iter()
            .flat_map(|name| SUFFIXES.map(|suffix| format!("{name}{suffix}")))
            .any(|name| {
                file_name.eq_ignore_ascii_case(&name)
                    && self.files.identity(file) == self.files.identity(&format!("{folder}{name}"))
            })
    }

    fn file(&self) -> Option<&str> {
        match &self.found {
            Found::File(path) => Some(path),
            _ => None,
        }
    }

    /// What tells the module from others, so that a script gets each one once.
    fn cache_key(&self) -> Option<String> {
        let path = self.file()?;
        let is_rust = self.rust_module(path).is_some();
        Some(if is_rust {
            path.to_owned()
        } else {
            self.files.identity(path)
        })
    }

    /// How errors show the file, which is also how `start_at_script` gets it back.
    fn chunk_name(&self) -> Option<String> {
        let path = self.file()?;
        let in_current_directory = self
            .current_directory()
            .and_then(|directory| path.strip_prefix(directory))
            .and_then(|path| path.strip_prefix('/'))
            // A folder here can have a name that looks like the start of another path.
            .filter(|path| !is_absolute(path) && drive_of(path).is_empty());
        Some(format!("@{}", in_current_directory.unwrap_or(path)))
    }

    fn configuration(&self) -> Configuration {
        let json = format!("{}/.luaurc", self.module_path);
        let luau = format!("{}{CONFIGURATION}.luau", self.module_path);
        let (status, path) = match (self.files.is_file(&json), self.files.is_file(&luau)) {
            (true, true) => (CONFIG_AMBIGUOUS, None),
            (true, false) => (CONFIG_PRESENT_JSON, Some(json)),
            (false, true) => (CONFIG_PRESENT_LUAU, Some(luau)),
            (false, false) => (CONFIG_ABSENT, None),
        };
        Configuration { status, path }
    }
}

/// Whether `\` separates names, and paths can start with a drive, or with `//` and a server. Elsewhere `\`
/// and `C:` are names like any other, and `//` is only another way to write `/`. The tests of this
/// crate check the rules for Windows, on every system.
const USE_WINDOWS_PATH_RULES: bool = cfg!(any(windows, test));

/// Resolves `.` and `..`, which never lead above the root. `None` if the path is not absolute, and
/// the directory where it starts is not known.
fn absolute(current_directory: Option<&str>, path: &str) -> Option<String> {
    let mut path = with_slashes(path);
    if path.starts_with('/') && !path.starts_with("//") {
        // Windows reads `/shop` on the drive or share of the current directory.
        let root = current_directory.map(|directory| split_root(directory).0);
        path.insert_str(0, root.filter(|root| !is_virtual(root)).unwrap_or(""));
    } else if !is_absolute(&path) {
        let directory = current_directory?;
        let drive = drive_of(&path);
        // `C:shop` is in the current directory of drive `C:`, which is only known if it is this one.
        if !drive.is_empty() && !drive.eq_ignore_ascii_case(drive_of(directory)) {
            return None;
        }
        path = format!("{directory}/{}", &path[drive.len()..]);
    }

    let (root, rest) = split_root(&path);
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    let parts: String = parts.iter().flat_map(|part| ["/", part]).collect();
    Some(format!("{root}{parts}"))
}

/// Writes a path for Windows with `/`, and with two in a row only at the start. A `.luaurc` can have
/// more, because Luau reads the `\\` of JSON as two characters.
fn with_slashes(path: &str) -> String {
    if !USE_WINDOWS_PATH_RULES {
        return path.to_owned();
    }
    let mut clean = String::with_capacity(path.len());
    for letter in path.chars() {
        let letter = if letter == '\\' { '/' } else { letter };
        let is_repeated = letter == '/' && clean.len() > 1 && clean.ends_with('/');
        if !is_repeated {
            clean.push(letter);
        }
    }
    clean
}

/// Splits an absolute path after what `..` cannot leave: nothing, a drive, a share with its server, or
/// the name behind an `@`.
fn split_root(path: &str) -> (&str, &str) {
    let slashes_in_root = if USE_WINDOWS_PATH_RULES && path.starts_with("//") {
        3
    } else {
        0
    };
    let end = path.match_indices('/').nth(slashes_in_root);
    path.split_at(end.map_or(path.len(), |(end, _)| end))
}

fn is_absolute(path: &str) -> bool {
    path[drive_of(path).len()..].starts_with('/') || is_virtual(path)
}

/// The `C:` at the start of the path, or nothing.
fn drive_of(path: &str) -> &str {
    match path.as_bytes() {
        [letter, b':', ..] if USE_WINDOWS_PATH_RULES && letter.is_ascii_alphabetic() => &path[..2],
        _ => "",
    }
}

/// Whether a path of [`Files`] is not on a disk.
pub fn is_virtual(path: &str) -> bool {
    path.starts_with('@')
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
                get_loadname: Some(get_path),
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

/// `None` if it is not UTF-8. Every path of [`Files`] is, so such a text cannot name one.
///
/// # Safety
/// `text` must end with a zero, and must stay as it is while the result is in use.
unsafe fn text<'a>(text: *const c_char) -> Option<&'a str> {
    // SAFETY: as above.
    unsafe { CStr::from_ptr(text) }.to_str().ok()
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
        // The library reads the path up to a zero byte, which could name another module. Left as it is:
        // the same in an alias of a `.config.luau`. Only the library sees what that file returns.
        if lua_type(l, 1) == LUA_TSTRING && text_at(l, 1).contains('\0') {
            raise(l, "the path of a module cannot have a zero byte");
        }
        text(script).is_some_and(|script| script.starts_with('@'))
    }
}

unsafe extern "C-unwind" fn reset(
    _: *mut lua_State,
    context: *mut c_void,
    script: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Some(script) = text(script).and_then(|script| script.strip_prefix('@')) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| navigator.start_at_script(script))
    }
}

unsafe extern "C-unwind" fn jump_to_alias(
    _: *mut lua_State,
    context: *mut c_void,
    path: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library.
    unsafe {
        let Some(path) = text(path) else {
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
        let Some(name) = text(name) else {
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
        let Some(name) = text(name) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| navigator.go_to_child(name))
    }
}

unsafe extern "C-unwind" fn is_module_present(_: *mut lua_State, context: *mut c_void) -> bool {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, |navigator| navigator.file().is_some()) }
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
        write(
            name.as_deref().map(str::as_bytes),
            buffer,
            buffer_size,
            size,
        )
    }
}

unsafe extern "C-unwind" fn get_path(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe {
        with_navigator(context, |navigator| {
            let path = navigator.file().map(str::as_bytes);
            write(path, buffer, buffer_size, size)
        })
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
        write(key.as_deref().map(str::as_bytes), buffer, buffer_size, size)
    }
}

unsafe extern "C-unwind" fn get_config_status(
    _: *mut lua_State,
    context: *mut c_void,
) -> ConfigStatus {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, |navigator| navigator.configuration().status) }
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
        let content = with_navigator(context, |navigator| {
            let path = navigator.configuration().path?;
            navigator.files.read(&path).ok()
        });
        write(content.as_deref(), buffer, buffer_size, size)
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

/// Leaves the module on top of `l`: its Rust functions, or what its file returns.
unsafe extern "C-unwind" fn load(
    l: *mut lua_State,
    context: *mut c_void,
    _required: *const c_char,
    chunk_name: *const c_char,
    load_name: *const c_char,
) -> c_int {
    // SAFETY: called by Luau's library, in a call with room for the few values pushed here. The
    // navigator is free again before the file runs, and may use `require` itself.
    unsafe {
        // It comes from `get_path`, so it is UTF-8.
        let path = text(load_name).unwrap_or_default();
        let rust_module = with_navigator(context, |navigator| navigator.rust_module(path));
        if let Some(module) = rust_module {
            push_module(l, module);
            return 1;
        }

        let source = with_navigator(context, |navigator| {
            // The error is not ours. A panic in its text must not get past `with_navigator`.
            let source = navigator.files.read(path);
            source.map_err(|error| format!("could not read '{path}': {error}"))
        });
        match source {
            Ok(source) => abort_on_panic(|| run_file(l, CStr::from_ptr(chunk_name), &source)),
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
