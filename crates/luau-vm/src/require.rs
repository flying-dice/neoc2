//! `require`, on Luau's own library for it. That one knows the rules for paths and aliases. This
//! says which file belongs to which module, and runs it. What a path means to `require` is up to the
//! host's [`Files`], so nothing takes one apart as a text for it. Only `module_path.rs` does, as Lute,
//! for `resolveModule`.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    ffi::{CStr, c_char, c_int, c_void},
    io, mem,
    path::{Path, PathBuf},
    ptr,
};

mod configuration;
mod module_path;
mod navigator;
mod relative_path;
mod resolve;
#[cfg(test)]
mod tests;

use luau_sys::*;

pub(crate) use navigator::Navigator;
use navigator::{ModuleSource, path_from_bytes, path_of};
pub(crate) use resolve::{keep_navigator, resolve_module, type_of_module};

use crate::{
    integer::add_types,
    limits::limiter_of,
    loaded,
    native::NativeModule,
    object::{ObjectType, push_loop, push_prepared_metatable, set_methods},
    permissions::Permissions,
    place::stack_lines,
    state::{
        NO_MEMORY, abort_on_panic, bytes_at, raise, raise_text, set_function, text_at,
        text_of_error,
    },
    tasks::with_tasks,
    vm::{Offer, load_source},
};

/// Where [`Vm::add_require`](crate::Vm::add_require) finds the files that scripts `require`.
///
/// The paths that lead from one module to another come from [`Self::locate`] or [`Self::alias`], or are made
/// from one of those by adding names and taking them away. Such a path is empty where nothing is left to
/// take away. Only [`Self::read`], [`Self::native_library`] and
/// [`Self::module_to_allow`] get another kind, the one from [`Self::real_path`]. [`Self::native_needs`] and
/// [`Self::load_native`] get the one from [`Self::native_library`].
///
/// A path that [`Self::locate`] or [`Self::alias`] returns must have no `..`, and on Windows no name like `D:pears` in the middle. Nothing is
/// found by one that has.
///
/// A panic in any of these functions ends the process. `read` and those for libraries can return an error instead.
pub trait Files {
    /// The path of a script from its name, or of an alias in a configuration, which is absolute or starts
    /// with `~` for the home folder. Without one, that script cannot load files.
    ///
    /// A script can choose any text as `name` with [`luau_functions`](crate::luau_functions): through `resolveModule`, and
    /// through the name that it gives to `load`, if what it loads calls `require`. As in Lute, `resolveModule` also gives scripts
    /// whole paths.
    fn locate(&self, name: &Path) -> Option<PathBuf>;

    /// Where the relative paths start that a script gives Lute's `resolveModule`. A folder for [`Self::locate`]. As in Lute, a program that goes to another
    /// folder changes it. `None` if the system does not say, such as when the folder was deleted.
    fn current_directory(&self) -> Option<PathBuf> {
        Some(".".into())
    }

    /// The name of a file, which errors show unless the script that needs it has a relative path as its name, such as `./main.luau`. Then the
    /// file gets one from there. [`Self::locate`] must find the file by both.
    fn name(&self, file: &Path) -> PathBuf;

    /// The one path that tells this file from others, whichever path leads to it. `None` for a folder, and if
    /// nothing is there. Scripts get one module for each such path, so a host that has two of them for a file,
    /// such as for hard links, gives them two modules. If two paths have the same one, the module finds other
    /// files from the path that came first.
    fn real_path(&self, file: &Path) -> Option<PathBuf>;

    fn is_directory(&self, path: &Path) -> bool;

    /// Whether the path itself is a symbolic link, wherever that leads to. Lute's `resolveModule` takes these for missing.
    fn is_link(&self, _path: &Path) -> bool {
        false
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>>;

    /// The library that takes the place of this file, which then only has the types of its functions. This does not open it. The host may already
    /// refuse another module with the same name from here on.
    /// The error says why there is one that cannot be loaded. For such a file, scripts need the permission that
    /// [`NativeLibrary::module_to_allow`] names, and not the one of [`Self::module_to_allow`].
    fn native_library(&self, _file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(None)
    }

    /// What a library from [`Self::native_library`] needs, as the `needs` of its package names it, once scripts are allowed its module.
    /// If this program does not have all of it, the library is not loaded. The default is nothing.
    fn native_needs(&self, _library: &Path) -> Result<BTreeSet<String>, String> {
        Ok(BTreeSet::new())
    }

    /// Loads a library from [`Self::native_library`], once scripts are allowed its module.
    fn load_native(&self, _library: &Path) -> Result<NativeModule, String> {
        Err("this program loads none".to_owned())
    }

    /// Called for each module that is loaded from a file, with its [`Self::name`] and the source from [`Self::read`]. For
    /// a host that shows where a script is. The default does nothing.
    fn note_source(&self, _name: &Path, _source: &[u8]) {}

    /// The path behind an alias, which is in lower case and without its `@`: a folder, or a module without its
    /// suffix, such as `/shop/pears` for `/shop/pears.luau`. It comes before what a configuration says, `.luaurc`
    /// or `.config.luau`, unless nothing is there.
    ///
    /// `from` is where the alias is used. For a script or module that is its path without the suffix, or the
    /// folder that an `init.luau` is the module of, if that has a name. For an alias in a configuration it is
    /// the folder of that.
    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf>;

    /// Whether scripts can leave out the `@` of an alias: `require("pears")` then means what `require("@pears")` means, with the same
    /// alias, module and permission. Such a bare name has only ASCII letters, digits, `-`, `_` and `.`, and not only dots.
    /// `resolveModule` and `typeofModule` in [`luau_functions`](crate::luau_functions) take it too.
    /// [`Vm::add_require`](crate::Vm::add_require) asks this once. The default is `false`, which is what Luau does.
    fn has_bare_packages(&self) -> bool {
        false
    }

    /// Whether scripts can write `require("shop:pears")` for `require("@shop/pears")`, and `require("shop://fruit/pears")` for
    /// `require("@shop/fruit/pears")`, which is the same alias, module and permission. Each part is such a bare name, and nothing is decoded. Any other
    /// path means what it does without this. `resolveModule` and `typeofModule` in [`luau_functions`](crate::luau_functions) take such a name too.
    /// A host with bare packages cannot have this too: then only those count. [`Vm::add_require`](crate::Vm::add_require) asks this once. The default is `false`.
    fn has_schemes(&self) -> bool {
        false
    }

    /// Whether what is at `from` can use this alias for the modules of [`Vm::add_require`](crate::Vm::add_require). Both are as for [`Self::alias`]. If
    /// not, the alias means what it does without these modules. So a host can keep some for Luau files of its own. The default is `true`.
    ///
    /// For source that a script has loaded itself, [`Self::offers_rust_to_loaded`] decides, because the script chooses the name that `from` would come from.
    fn offers_rust(&self, _name: &str, _from: &Path) -> bool {
        true
    }

    /// As [`Self::offers_rust`], for source that a script has loaded with [`luau_functions`](crate::luau_functions), whatever name it gave that. This also
    /// decides for other code that cannot be told apart from it: a file with the same name, and all code once scripts have used more than 1000 names in the VM.
    ///
    /// The default asks [`Self::offers_rust`] with an empty path, which is in no folder. So a host that offers an alias only to some folders keeps it from
    /// this source. A host that offers it everywhere but in some folders must decide here.
    fn offers_rust_to_loaded(&self, name: &str) -> bool {
        self.offers_rust(name, Path::new(""))
    }

    /// The module that a script must be [allowed](crate::Permissions) before it gets this file, which comes as the path
    /// from [`Self::real_path`]. For Luau files of the host itself.
    /// Without one, which is the default, every script gets the file.
    fn module_to_allow(&self, _file: &Path) -> Option<String> {
        None
    }

    /// The module that scripts must be [allowed](crate::Permissions) before `typeofModule("-")` in [`luau_functions`](crate::luau_functions)
    /// calls [`Self::read_input`]. Without one, which is the default, nothing is there.
    fn module_for_input(&self) -> Option<&'static str> {
        None
    }

    /// All that comes in on stdin until its end.
    fn read_input(&self) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// The source at a path that a script gives `typeofModule` in [`luau_functions`](crate::luau_functions), or that this finds from there. Scripts can choose
    /// any path. The default goes the same way as for a module.
    fn read_as_written(&self, path: &Path) -> io::Result<Vec<u8>> {
        let file = self.locate(path).and_then(|path| self.real_path(&path));
        self.read(&file.ok_or(io::ErrorKind::NotFound)?)
    }

    /// Whether [`Self::read_as_written`] would find a file there, and no link.
    fn is_file_as_written(&self, path: &Path) -> bool {
        self.locate(path)
            .is_some_and(|path| self.real_path(&path).is_some() && !self.is_link(&path))
    }

    /// The last folder, on the way out from this script or module, whose configuration has aliases for it, such as the one of an
    /// installed package. `None` if there is no such limit.
    fn outermost_configuration_folder(&self, _file: &Path) -> Option<PathBuf> {
        None
    }
}

/// A library that was found, but not opened: that already runs its code, which can do whatever this program can.
pub struct NativeLibrary {
    pub path: PathBuf,
    /// The name by which scripts must be [allowed](crate::Permissions) to load it.
    pub module_to_allow: String,
    /// The file that scripts load it by, as people get to see it.
    pub origin: String,
}

/// Rust functions that scripts load together, as in `require("@shop/stock")`.
///
/// ```
/// # use std::path::{Path, PathBuf};
/// # struct NoFiles;
/// # impl luau_vm::Files for NoFiles {
/// #     fn locate(&self, name: &Path) -> Option<PathBuf> { Some(name.into()) }
/// #     fn name(&self, file: &Path) -> PathBuf { file.into() }
/// #     fn real_path(&self, _: &Path) -> Option<PathBuf> { None }
/// #     fn is_directory(&self, _: &Path) -> bool { false }
/// #     fn read(&self, _: &Path) -> std::io::Result<Vec<u8>> { unreachable!() }
/// #     fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> { None }
/// # }
/// use luau_vm::{Everything, Module, Offer};
///
/// const NUMBERS: Module = Module {
///     name: c"@shop/numbers",
///     functions: || vec![Offer::new(c"double", |number: f64| number * 2.0)],
///     methods_of: None,
///     modules: Vec::new,
///     refused: Vec::new,
/// };
///
/// let mut vm = luau_vm::Vm::new()?;
/// # let files = NoFiles;
/// vm.add_require(files, &[NUMBERS], Everything)?;
/// vm.run(c"@example", br#"assert(require("@shop/numbers").double(4) == 8)"#)?;
/// # Ok::<(), luau_vm::Error>(())
/// ```
pub struct Module {
    /// What a script gives to `require`, such as `@shop/stock`: an `@` and at least two parts, of which
    /// the first is in lower case, as Luau's library asks for it. For a module inside another one,
    /// its name there.
    pub name: &'static CStr,
    /// Called when a script asks for the module, or for the one that it is in, so that others do not pay
    /// for it. Each [`Vm::run`](crate::Vm::run) loads its modules again, and so calls it again. A
    /// panic in it ends the process.
    pub functions: fn() -> Vec<Offer>,
    /// The type that these functions are for, if it is one. A script can then write `basket:count()` for
    /// `shop.Basket.count(basket)`, also for a value that it got elsewhere. If several modules are for one type, this
    /// goes for the one that was loaded last.
    pub methods_of: Option<ObjectType>,
    /// Makes the modules inside this one, when `functions` makes its functions, and for [`Self::names_to_allow`]. At most 100 can be inside each
    /// other, this one included: with more, `require` raises an error.
    pub modules: fn() -> Vec<Module>,
    /// What a script finds here in Rust, but cannot have. To read such a name is an error with the reason. A
    /// loop over the module leaves it out.
    ///
    /// It is a function, like the others here, so that a program starts no slower with a large module: the
    /// system has to correct each address in its data first. It must give the same each time, because it is called
    /// again for a name that is not there.
    pub refused: RefusedNames,
}

impl Module {
    /// The names for [`Permissions`]: its own, and that of each module directly inside it, which brings all that is
    /// inside that one. A script's use of `@shop/stock/fruit` is always asked about by that name. So if a person allows
    /// `@shop/stock` and that is to cover it, [`Permissions::is_allowed`] must say yes to both.
    pub fn names_to_allow(&self) -> Vec<String> {
        let inside = (self.modules)().into_iter();
        let mut names = vec![self.name.to_string_lossy().into_owned()];
        names.extend(inside.map(|inside| name_to_allow(self.name, inside.name)));
        names
    }
}

/// Luau keeps one as an address, so what reads that must have the same type as what wrote it.
type RefusedNames = fn() -> Vec<Refused>;

/// Names that scripts cannot have, all for one reason.
pub struct Refused {
    /// As in "`transmute` is not available: it is unsafe".
    pub reason: &'static str,
    /// With one space between two of them. A crate can have thousands, so they are one text.
    pub names: &'static str,
}

/// Pushes a `require` that looks for files with the navigator.
///
/// # Safety
/// `l` must be running a protected call, and the navigator must live as long as the VM.
pub(crate) unsafe fn push_require(l: *mut lua_State, navigator: *mut Navigator) {
    // SAFETY: as above, so nothing else is using the navigator now. `configure` fills in what the functions below need.
    unsafe {
        let context = navigator.cast();
        let (has_bare_packages, has_schemes) = with_navigator(context, |navigator| {
            (navigator.has_bare_packages(), navigator.has_schemes())
        });
        let push = if has_bare_packages {
            lute_push_require_with_bare_packages
        } else if has_schemes {
            lute_push_require_with_schemes
        } else {
            luarequire_pushrequire
        };
        push(l, configure, context);
    }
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
                // The library wants a name to load by. `load` does not use it, so any that is always there will do.
                get_loadname: Some(get_cache_key),
                get_cache_key: Some(get_cache_key),
                get_config_status: Some(get_config_status),
                get_alias: None,
                get_config: Some(get_config),
                get_luau_config_timeout: Some(get_luau_config_timeout),
                load: Some(load),
            },
        );
    }
}

// Luau's library calls everything from here on, with the navigator as the context and with texts
// that end with a zero. Only `load` runs something that can call `require` again, so only `load` can be
// running twice. A configuration runs in a VM of its own, which has no `require`.

/// # Safety
/// `context` must come from `push_require`, and nothing else may be using the navigator.
unsafe fn with_navigator<R>(context: *mut c_void, ask: impl FnOnce(&mut Navigator) -> R) -> R {
    // SAFETY: as above.
    abort_on_panic(|| ask(unsafe { &mut *context.cast::<Navigator>() }))
}

/// Only files have a place from where to look. Their names start with `@`. This is the first that the library
/// calls for a `require`, so it also refuses a path that the library would read wrongly.
unsafe extern "C-unwind" fn is_require_allowed(
    l: *mut lua_State,
    _: *mut c_void,
    script: *const c_char,
) -> bool {
    // SAFETY: called by Luau's library, in a protected call.
    unsafe {
        refuse_zero_byte(l);
        script_name(script).is_some()
    }
}

/// The library reads the path of a module up to a zero byte, which could name another module.
///
/// # Safety
/// `l` must be running the `require` of Luau's library, in a protected call.
unsafe fn refuse_zero_byte(l: *mut lua_State) {
    // SAFETY: the library has the path at index 1 now, but does not promise that. If another version has it
    // elsewhere, what is there may be no text, and `bytes_at` needs one.
    unsafe {
        if lua_type(l, 1) == LUA_TSTRING && bytes_at(l, 1).contains(&0) {
            raise(l, "the path of a module cannot have a zero byte");
        }
    }
}

/// What is behind the `@` of the script of a file. `None` for any other script, and if no path has these bytes.
///
/// # Safety
/// `script` must end with a zero, and must stay as it is while the result is in use.
unsafe fn script_name<'a>(script: *const c_char) -> Option<Cow<'a, Path>> {
    // SAFETY: as above. What is behind the first byte ends with the same zero.
    unsafe {
        if script.cast::<u8>().read() != b'@' {
            return None;
        }
        path_of(CStr::from_ptr(script.add(1)))
    }
}

/// The library calls this for each `require`, before it asks for an alias.
unsafe extern "C-unwind" fn reset(
    l: *mut lua_State,
    context: *mut c_void,
    script: *const c_char,
) -> NavigateResult {
    // SAFETY: called by Luau's library, in the call of `require`, with room for a few values.
    unsafe {
        let is_loaded = loaded::is_maybe_requirer(l);
        with_navigator(context, |navigator| {
            navigator.set_requirer_loaded(is_loaded);
        });
        go_to_named_script(context, script, Navigator::start_at_script)
    }
}

/// Has the navigator go to the script with this name, in one of the ways that it has for that.
///
/// # Safety
/// As for [`with_navigator`] and [`script_name`].
unsafe fn go_to_named_script(
    context: *mut c_void,
    script: *const c_char,
    go_to_script: fn(&mut Navigator, &Path) -> NavigateResult,
) -> NavigateResult {
    // SAFETY: as above.
    unsafe {
        let Some(name) = script_name(script) else {
            return NAVIGATE_NOT_FOUND;
        };
        with_navigator(context, |navigator| go_to_script(navigator, &name))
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
        with_navigator(context, |navigator| navigator.go_to_configured(&path))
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
        count_alias(l, context, MAX_ALIASES);
        with_navigator(context, |navigator| navigator.go_to_alias(name))
    }
}

/// Luau's library calls itself for an alias that names another alias, and has no limit of its own.
const MAX_ALIASES: usize = 100;

/// # Safety
/// As for [`with_navigator`], and `l` must be running a protected call.
unsafe fn count_alias(l: *mut lua_State, context: *mut c_void, most: usize) {
    // SAFETY: as above.
    unsafe {
        if !with_navigator(context, |navigator| navigator.count_alias() <= most) {
            raise(l, "too many aliases that name another alias");
        }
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
        with_navigator(context, |navigator| navigator.go_to_child(&name))
    }
}

unsafe extern "C-unwind" fn is_module_present(_: *mut lua_State, context: *mut c_void) -> bool {
    // SAFETY: called by Luau's library.
    unsafe { with_navigator(context, |navigator| navigator.is_module_present()) }
}

unsafe extern "C-unwind" fn get_chunkname(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe { write_name(context, Navigator::chunk_name, buffer, buffer_size, size) }
}

unsafe extern "C-unwind" fn get_cache_key(
    _: *mut lua_State,
    context: *mut c_void,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: called by Luau's library.
    unsafe { write_name(context, Navigator::cache_key, buffer, buffer_size, size) }
}

/// # Safety
/// As for [`with_navigator`] and [`write`].
unsafe fn write_name(
    context: *mut c_void,
    name_of: fn(&Navigator) -> Option<Vec<u8>>,
    buffer: *mut c_char,
    buffer_size: usize,
    size: *mut usize,
) -> WriteResult {
    // SAFETY: as above.
    unsafe {
        let name = with_navigator(context, |navigator| name_of(navigator));
        write(name.as_deref(), buffer, buffer_size, size)
    }
}

/// `l` is not the VM of the script here, but the one of the configuration. Nothing else is called between
/// making that VM and running it, so this also prepares it.
unsafe extern "C-unwind" fn get_luau_config_timeout(l: *mut lua_State, _: *mut c_void) -> c_int {
    // SAFETY: called by Luau's library, right before it runs the configuration.
    unsafe { configuration::limit_and_prepare(l) }
}

unsafe extern "C-unwind" fn get_config_status(
    l: *mut lua_State,
    context: *mut c_void,
) -> ConfigStatus {
    // SAFETY: called by Luau's library.
    unsafe { find_configuration(l, context, Navigator::read_configuration) }
}

/// The library compiles what is found, and would overflow the stack with syntax that is nested too deeply. It also loads the result before
/// anything holds the VM of the configuration to a limit.
///
/// # Safety
/// As for [`with_navigator`], and `l` must be running a protected call.
unsafe fn find_configuration(
    l: *mut lua_State,
    context: *mut c_void,
    read: fn(&mut Navigator) -> ConfigStatus,
) -> ConfigStatus {
    // SAFETY: as above. The text stays as it is during the call.
    unsafe {
        let status = with_navigator(context, read);
        if status != CONFIG_PRESENT_LUAU {
            return status;
        }
        // It only goes back if it can run. So nothing keeps it after an error, also after one of C++ without memory.
        let Some(source) = with_navigator(context, Navigator::take_configuration) else {
            return status;
        };
        let problem = lute_configuration_problem(source.as_ptr().cast(), source.len());
        if !problem.is_null() {
            drop(source);
            raise(l, CStr::from_ptr(problem).to_str().unwrap_or_default());
        }
        with_navigator(context, |navigator| navigator.keep_configuration(source));
        status
    }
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
            let result = write(navigator.configuration(), buffer, buffer_size, size);
            if result == WRITE_SUCCESS {
                navigator.take_configuration();
            }
            result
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

/// Leaves the module on top of `l`: its Rust functions, those of a native library, or what its file returns.
unsafe extern "C-unwind" fn load(
    l: *mut lua_State,
    context: *mut c_void,
    required: *const c_char,
    chunk_name: *const c_char,
    _load_name: *const c_char,
) -> c_int {
    // SAFETY: called by Luau's library, in a call with room for the few values pushed here. The
    // navigator is free again before the file runs, and may use `require` itself.
    unsafe {
        // Luau's library found this module just before, and has gone nowhere since.
        let native = with_navigator(context, |navigator| navigator.native_library());
        let native = native.unwrap_or_else(|message| raise(l, &message));
        let permissions = with_navigator(context, |navigator| navigator.permissions());
        if let Some(library) = native {
            let origin = Some(&*library.origin);
            allow_or_raise(l, &*permissions, &library.module_to_allow, origin);
            let offers = with_tasks(l, |tasks| tasks.native_offers);
            match with_navigator(context, |navigator| navigator.load_native(&library, offers)) {
                Ok(module) => module.push(l),
                Err(message) => raise(l, &message),
            }
            return 1;
        }
        if let Some(module) = with_navigator(context, |navigator| navigator.module_to_allow()) {
            allow_or_raise(l, &*permissions, &module, None);
        }
        match with_navigator(context, |navigator| navigator.source()) {
            Ok(ModuleSource::Rust { name, layers }) => push_module(l, context, name, &layers),
            Ok(ModuleSource::File(source)) => {
                abort_on_panic(|| {
                    run_file(
                        l,
                        CStr::from_ptr(required),
                        CStr::from_ptr(chunk_name),
                        source,
                    )
                });
            }
            Err(message) => raise(l, &message),
        }
    }
    1
}

/// Runs the source in a state with globals of its own, and leaves its result on top of `l`. If the source does not load, fails, waits, or does not
/// return exactly one value, that is an error with the texts of Lute, and with the lines where the module was. `required` is what the script has
/// written to get it.
///
/// # Safety
/// `l` must be running a call, with room for a few values.
unsafe fn run_file(l: *mut lua_State, required: &CStr, chunk_name: &CStr, source: Vec<u8>) {
    // SAFETY: as above. The stack of `l` keeps `state` alive. A failed run leaves its error on top
    // of `state`, whatever kind of value that is.
    unsafe {
        // Made from the main state, so that it does not get the globals of `l`.
        let main = lua_mainthread(l);
        let state = lua_newthread(main);
        lua_xmove(main, l, 1);
        luaL_sandboxthread(state);
        limiter_of(l).requests.share(l, state);

        let is_loaded = load_source(state, chunk_name, &source);
        // The file can load others, which would keep the sources of all of them in memory.
        drop(source);
        // Without one, its error is on top as after a failed run.
        let status = is_loaded.then(|| lua_resume(state, l, 0));
        let mut problem = match status {
            Some(LUA_OK) if lua_gettop(state) == 1 => {
                lua_xmove(state, l, 1);
                lua_remove(l, -2);
                return;
            }
            Some(LUA_OK) => {
                /// Lute makes this text in a buffer of Luau, which cuts it.
                const MOST_BYTES: usize = 511;

                let required = required.to_bytes();
                let mut text = [
                    b"module ",
                    &required[..required.len().min(MOST_BYTES)],
                    b" must return a single value, if it has no return value, you should explicitly return `nil`\n",
                ]
                .concat();
                text.truncate(MOST_BYTES);
                text
            }
            // It goes on later all the same, once what it waits for is there.
            Some(LUA_YIELD) => b"module can not yield\n".to_vec(),
            _ => text_of_error(state, lua_gettop(state))
                .unwrap_or_else(|| b"unknown error while running module\n".to_vec()),
        };
        let lines = stack_lines(state);
        // The error is of any size, but a failed `reserve` would end the program.
        if problem.try_reserve_exact(lines.len()).is_err() {
            problem = NO_MEMORY.into();
        }
        problem.extend(lines);
        raise_text(l, &problem)
    }
}

/// The reason if the name is one of those that scripts cannot have.
fn refusal(refused: &[Refused], name: &[u8]) -> Option<&'static str> {
    let has_name = |refused: &&Refused| {
        let mut names = refused.names.split(' ');
        names.any(|one| one.as_bytes() == name)
    };
    refused.iter().find(has_name).map(|refused| refused.reason)
}

/// A table for a script: what several modules with the same name have, of which each changes those before it.
#[derive(Default)]
struct Table {
    functions: Vec<Offer>,
    methods_of: Option<ObjectType>,
    inside: Vec<(&'static CStr, Table)>,
    /// In the order of the modules.
    refused: Vec<RefusedNames>,
}

/// How many modules can be inside each other. That of the crate is the first.
const DEEPEST_MODULE: usize = 100;

impl Table {
    /// Fails at a module that is too deep, as one that has itself inside would always be.
    fn add(&mut self, module: &Module, depth: usize) -> Result<(), &'static str> {
        if depth > DEEPEST_MODULE {
            return Err("too many modules inside each other");
        }
        // Two other names could look the same to the host that is asked about them.
        if module.name.to_str().is_err() {
            return Err("the name of a module is not UTF-8");
        }
        let refused = (module.refused)();
        let is_not_refused = |name: &CStr| refusal(&refused, name.to_bytes()).is_none();
        let (mut functions, modules) = ((module.functions)(), (module.modules)());
        let is_module = |name: &CStr| modules.iter().any(|module| module.name == name);
        // Else a script would get the function for a module that it has to ask for.
        functions.retain(|offer| !is_module(offer.name));
        let is_function = |name: &CStr| functions.iter().any(|offer| offer.name == name);
        self.functions
            .retain(|offer| is_not_refused(offer.name) && !is_module(offer.name));
        self.inside
            .retain(|(name, _)| is_not_refused(name) && !is_function(name));
        self.functions.extend(functions);
        self.methods_of = module.methods_of.or(self.methods_of);
        for module in modules {
            let mut inside = self.inside.iter_mut();
            if let Some((_, table)) = inside.find(|(name, _)| *name == module.name) {
                table.add(&module, depth + 1)?;
            } else {
                let mut table = Self::default();
                table.add(&module, depth + 1)?;
                self.inside.push((module.name, table));
            }
        }
        if !refused.is_empty() {
            self.refused.push(module.refused);
        }
        Ok(())
    }
}

/// The table that these modules with the same name are together.
///
/// # Safety
/// `l` must be running a protected call.
unsafe fn table_of(l: *mut lua_State, layers: &[&'static Module]) -> Table {
    let mut table = Table::default();
    let added = abort_on_panic(|| layers.iter().try_for_each(|module| table.add(module, 1)));
    if let Err(problem) = added {
        // SAFETY: as above. Raising drops the table.
        unsafe { raise(l, problem) }
    }
    table
}

/// Raises an error if the script does not get the module, at the line that the running call comes from.
///
/// # Safety
/// `l` must be running a protected call, with room for two values.
unsafe fn allow_or_raise(
    l: *mut lua_State,
    permissions: &dyn Permissions,
    module: &str,
    origin: Option<&str>,
) {
    if abort_on_panic(|| permissions.is_allowed(module, origin)) {
        return;
    }
    // SAFETY: as above.
    unsafe {
        let is_maybe_loaded = loaded::is_maybe_at(l, 1);
        luaL_where(l, 1);
        let place = text_at(l, -1);
        lua_settop(l, -2);
        let mut place = place.strip_suffix(": ").unwrap_or(&place).to_owned();
        if is_maybe_loaded && !place.is_empty() {
            // This also keeps the host from showing that line of the file, see `Permissions::ask`.
            place += ", or source that a script has loaded under this name";
        }
        if let Err(denial) = abort_on_panic(|| permissions.ask(module, origin, &place)) {
            raise(l, &denial);
        }
    }
}

/// The name by which people allow a module inside another one.
fn name_to_allow(module: &CStr, inside: &CStr) -> String {
    format!("{}/{}", module.to_string_lossy(), inside.to_string_lossy())
}

/// Pushes the modules with this name as one. What is inside it and not allowed yet, a script asks for by reading it.
///
/// # Safety
/// `l` must be running a protected call, and `context` must come from `push_require`.
unsafe fn push_module(
    l: *mut lua_State,
    context: *mut c_void,
    name: &'static CStr,
    layers: &[&'static Module],
) {
    // SAFETY: as above. The navigator is free while the host is asked.
    unsafe {
        let permissions = with_navigator(context, |navigator| navigator.permissions());
        let mut table = table_of(l, layers);
        if !table.functions.is_empty() {
            allow_or_raise(l, &*permissions, &name.to_string_lossy(), None);
        }
        let is_allowed =
            |inside_name| permissions.is_allowed(&name_to_allow(name, inside_name), None);
        let modules = mem::take(&mut table.inside).into_iter();
        let (allowed, others) = abort_on_panic(|| {
            modules.partition::<Vec<_>, _>(|(inside_name, _)| is_allowed(inside_name))
        });
        table.inside = allowed;
        let not_allowed_yet = (!others.is_empty()).then_some(NotAllowedYet {
            context,
            module: name,
            inside: others,
        });
        push_table(l, &table, not_allowed_yet.as_ref());
        push_methods(l, &table);
        publish_methods(l);
    }
}

/// What is inside a module and not allowed yet.
struct NotAllowedYet {
    /// The one from `push_require`.
    context: *mut c_void,
    module: &'static CStr,
    inside: Vec<(&'static CStr, Table)>,
}

/// Pushes the table for a script. What is in `not_allowed_yet` is there too, but reading that asks the host. The types get no
/// methods from it: [`publish_methods`] does that once the script has the module.
///
/// # Safety
/// `l` must be running a protected call. The context in `not_allowed_yet` must come from `push_require`, and so stay valid as
/// long as the VM.
unsafe fn push_table(l: *mut lua_State, table: &Table, not_allowed_yet: Option<&NotAllowedYet>) {
    // SAFETY: as above. Luau copies the names. Each level leaves its table on the stack.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules inside modules".as_ptr());
        if table
            .functions
            .iter()
            .any(|offer| offer.needs_integer_types)
        {
            add_types(l);
        }
        lua_createtable(l, 0, table.functions.len().try_into().unwrap_or(0));
        for offer in &table.functions {
            set_function(l, -2, offer.name, offer.function);
        }
        set_modules(l, &table.inside);
        if let Some(not_allowed_yet) = not_allowed_yet {
            push_metatable_that_asks(l, not_allowed_yet, &table.refused);
            lua_setmetatable(l, -2);
        } else if !table.refused.is_empty() {
            push_metatable_of_refused(l, &table.refused);
            lua_setmetatable(l, -2);
        }
        lua_setreadonly(l, -1, 1);
    }
}

/// Adds the modules to the table on top of the stack.
///
/// # Safety
/// `l` must be running a protected call, with room for a value.
unsafe fn set_modules(l: *mut lua_State, modules: &[(&'static CStr, Table)]) {
    for (name, table) in modules {
        // SAFETY: as above.
        unsafe {
            push_table(l, table, None);
            lua_setfield(l, -2, name.as_ptr());
        }
    }
}

/// Pushes a list for [`publish_methods`]. Each type in the module has three places there, one after the other: its metatable, the table with
/// its functions, and what [`push_loop`] pushes. This does all that can fail, so a module that fails leaves the types as they were.
///
/// # Safety
/// `l` must be running a protected call, with the result of `push_table` for the same table on top.
unsafe fn push_methods(l: *mut lua_State, table: &Table) {
    // SAFETY: as above.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"methods of types".as_ptr());
        lua_createtable(l, 0, 0);
        let list = lua_gettop(l);
        lua_pushvalue(l, -2);
        add_methods(l, list, table);
        lua_settop(l, list);
    }
}

/// Adds the types in this table, which is also on top of the stack, to the list at that index.
///
/// # Safety
/// As for `push_methods`. The index must count from the bottom of the stack, because more comes on top.
unsafe fn add_methods(l: *mut lua_State, list_index: c_int, table: &Table) {
    // SAFETY: as above.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules inside modules".as_ptr());
        if let Some(of) = table.methods_of {
            let next = lua_objlen(l, list_index) + 1;
            push_prepared_metatable(l, of);
            lua_rawseti(l, list_index, next);
            lua_pushvalue(l, -1);
            lua_rawseti(l, list_index, next + 1);
            push_loop(l, of);
            lua_rawseti(l, list_index, next + 2);
        }
        for (name, inside) in &table.inside {
            lua_rawgetfield(l, -1, name.as_ptr());
            add_methods(l, list_index, inside);
            lua_settop(l, -2);
        }
    }
}

/// Takes a list from [`push_methods`] off the stack, and gives the types their methods and loops. Raises no error.
///
/// # Safety
/// `l` must be running a protected call, with room for a few values, and the list on top.
unsafe fn publish_methods(l: *mut lua_State) {
    // SAFETY: as above.
    unsafe {
        for place in (1..=lua_objlen(l, -1)).step_by(3) {
            lua_rawgeti(l, -1, place);
            lua_rawgeti(l, -2, place + 1);
            lua_rawgeti(l, -3, place + 2);
            set_methods(l);
            lua_settop(l, -2);
        }
        lua_settop(l, -2);
    }
}

/// The upvalues of `find_or_ask`, in the order in which `push_metatable_that_asks` pushes them.
const CONTEXT: c_int = FIRST_UPVALUE;
const MODULE_NAME: c_int = FIRST_UPVALUE - 1;
/// A table of the modules that need a question, which no script can reach.
const TO_ASK_FOR: c_int = FIRST_UPVALUE - 2;
/// The same for those that were allowed since.
const ALLOWED_SINCE: c_int = FIRST_UPVALUE - 3;
/// For each module that needs a question, the list from `push_methods`.
const METHODS: c_int = FIRST_UPVALUE - 4;
/// The table from `push_refused`.
const REFUSED: c_int = FIRST_UPVALUE - 5;
const UPVALUES: c_int = CONTEXT - REFUSED + 1;

/// For a module that has some inside it which are not allowed yet.
///
/// # Safety
/// `l` must be running a protected call, and the context must come from `push_require`.
unsafe fn push_metatable_that_asks(
    l: *mut lua_State,
    not_allowed_yet: &NotAllowedYet,
    refused: &[RefusedNames],
) {
    // SAFETY: as above. `find_or_ask` gets the upvalues that it needs, and the metatable is read-only for scripts.
    unsafe {
        luaL_checkstack(l, LUA_MINSTACK, c"modules to ask for".as_ptr());
        lua_createtable(l, 0, 1);
        lua_pushlightuserdatatagged(l, not_allowed_yet.context, 0);
        lua_pushstring(l, not_allowed_yet.module.as_ptr());
        lua_createtable(l, 0, 0);
        let to_ask_for_index = lua_gettop(l);
        lua_createtable(l, 0, 0); // For `ALLOWED_SINCE`.
        lua_createtable(l, 0, 0);
        let methods_index = lua_gettop(l);
        for (name, table) in &not_allowed_yet.inside {
            push_table(l, table, None);
            push_methods(l, table);
            lua_setfield(l, methods_index, name.as_ptr());
            lua_setfield(l, to_ask_for_index, name.as_ptr());
        }
        push_refused(l, refused);
        set_index(l, find_or_ask, UPVALUES);
    }
}

/// Makes the function with these upvalues, which are on top of the stack, the `__index` of the metatable below them.
///
/// # Safety
/// `l` must be running a protected call, and the function must expect these upvalues.
unsafe fn set_index(l: *mut lua_State, function: lua_CFunction, upvalues: c_int) {
    // SAFETY: as above. No script can change the metatable afterwards.
    unsafe {
        lua_pushcclosurek(l, Some(function), c"__index".as_ptr(), upvalues, None);
        lua_setfield(l, -2, c"__index".as_ptr());
        lua_setreadonly(l, -1, 1);
    }
}

/// Gives the module inside this one with the name at index 2. Asks the host if it is not allowed yet, and raises the
/// error if it stays so. For any other name it does the same as [`index_of_refused`].
///
/// # Safety
/// Only for Luau, as the function from [`push_metatable_that_asks`]. A script can call it with any arguments.
unsafe extern "C-unwind" fn find_or_ask(l: *mut lua_State) -> c_int {
    abort_on_panic(|| {
        // SAFETY: the call is running, with room for a few values. The upvalues are those of
        // `push_metatable_that_asks`.
        unsafe {
            if lua_type(l, 2) != LUA_TSTRING {
                return 0;
            }
            lua_pushvalue(l, 2);
            if lua_rawget(l, ALLOWED_SINCE) != LUA_TNIL {
                return 1;
            }
            lua_pushvalue(l, 2);
            if lua_rawget(l, TO_ASK_FOR) == LUA_TNIL {
                raise_if_name_refused(l, REFUSED, bytes_at(l, 2));
                return 0;
            }
            let context = lua_touserdata(l, CONTEXT);
            let text = |index| CStr::from_ptr(lua_tolstring(l, index, ptr::null_mut()));
            let permissions = with_navigator(context, |navigator| navigator.permissions());
            let module = name_to_allow(text(MODULE_NAME), text(2));
            allow_or_raise(l, &*permissions, &module, None);
            lua_pushvalue(l, 2);
            lua_pushvalue(l, -2);
            lua_rawset(l, ALLOWED_SINCE);
            // Last, because the script does not have the module if anything above fails.
            lua_pushvalue(l, 2);
            lua_rawget(l, METHODS);
            publish_methods(l);
            1
        }
    })
}

/// Raises the reason if one of the functions in this table refuses the name. Otherwise it does nothing.
///
/// # Safety
/// `l` must be running a protected call, with room for two values, and the table must come from [`push_refused`].
unsafe fn raise_if_name_refused(l: *mut lua_State, table: c_int, name: &[u8]) {
    let next = |place| {
        // SAFETY: as above. Behind the last one Luau gives null, which is `None`.
        unsafe {
            lua_rawgeti(l, table, place);
            let function = lua_touserdata(l, -1);
            lua_settop(l, -2);
            mem::transmute::<*mut c_void, Option<RefusedNames>>(function)
        }
    };
    let mut layers = (1..).map_while(next);
    if let Some(reason) = abort_on_panic(|| layers.find_map(|refused| refusal(&refused(), name))) {
        let name = String::from_utf8_lossy(name);
        // SAFETY: as above.
        unsafe { raise(l, format_args!("{name} is not available: {reason}")) }
    }
}

/// Luau only asks this metatable for what the module does not have, so the rest costs nothing.
///
/// # Safety
/// `l` must be running a protected call.
unsafe fn push_metatable_of_refused(l: *mut lua_State, layers: &[RefusedNames]) {
    // SAFETY: as above. `index_of_refused` gets the upvalue that it needs, and it is read-only for scripts.
    unsafe {
        lua_createtable(l, 0, 1);
        push_refused(l, layers);
        set_index(l, index_of_refused, 1);
    }
}

/// Pushes a table of these functions for [`raise_if_name_refused`].
///
/// # Safety
/// `l` must be running a protected call, with room for two values.
unsafe fn push_refused(l: *mut lua_State, layers: &[RefusedNames]) {
    // SAFETY: as above.
    unsafe {
        lua_createtable(l, 0, 0);
        // The reason of the last module counts.
        for (place, &refused) in (1..).zip(layers.iter().rev()) {
            lua_pushlightuserdatatagged(l, refused as *mut c_void, 0);
            lua_rawseti(l, -2, place);
        }
    }
}

/// Raises the reason if a script cannot have the name at index 2. Otherwise it is `nil`, as in any table.
///
/// # Safety
/// Only for Luau, as a function from [`push_metatable_of_refused`]. A script can call it with any arguments.
unsafe extern "C-unwind" fn index_of_refused(l: *mut lua_State) -> c_int {
    abort_on_panic(|| {
        // SAFETY: the call is running, with room for a few values. The upvalue is the table from
        // `push_refused`, which `push_metatable_of_refused` passes on.
        unsafe {
            if lua_type(l, 2) == LUA_TSTRING {
                raise_if_name_refused(l, FIRST_UPVALUE, bytes_at(l, 2));
            }
        }
        0
    })
}
