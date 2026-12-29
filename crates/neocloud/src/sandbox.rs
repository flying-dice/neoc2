//! What the scripts of an app can load: its own files, the part of Lute's library that reaches nothing outside of the app, and `@sqlx` for its own database.

use std::{
    io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use luau_vm::{Files, Module, NativeLibrary, NativeModule, Offer, Permissions, TextError};
use lute_library::{
    files::{self as library, has_library_prefix},
    names::{REACH_NOTHING, name_to_allow},
    nothing_in,
};

use crate::{app::App, database, serving};

/// Nothing else is there, so that a mistake in [`Allowed`] opens nothing.
pub const MODULES: &[Module] = &[
    Module {
        modules: modules_of_lute,
        ..nothing_in(c"@rust/lute")
    },
    lute_library::TASK,
    lute_library::VM,
    lute_library::TIME,
    lute_library::CRYPTO,
    lute_library::HANDLES,
    lute_library::REQUESTS,
];

fn modules_of_lute() -> Vec<Module> {
    let bindings = (lute_library::LUTE.modules)();
    let crypto = bindings
        .into_iter()
        .filter(|module| module.name == c"crypto");
    crypto
        .chain([PASSWORDS, serving::MODULE, NET_CLIENT])
        .collect()
}

/// Takes the place of these two functions. Each call of them needs 1 GiB, which the limit of a VM does not count, and holds up its VM for seconds.
const PASSWORDS: Module = Module {
    functions: || {
        let names = [c"hash_password", c"is_password"];
        names.map(|name| Offer::new(name, refuse_passwords)).into()
    },
    ..nothing_in(c"crypto")
};

fn refuse_passwords() -> Result<(), TextError> {
    let problem = "NeoCloud does not offer the password functions of `@lute/crypto` to apps";
    Err(TextError(problem.to_owned()))
}

/// `@lute/net` loads this with the server, and takes some of the functions already then. So they are there, and each call is an error.
const NET_CLIENT: Module = Module {
    functions: || {
        let names = [
            c"close",
            c"connect",
            c"is_closed",
            c"is_file",
            c"next_event",
            c"request",
            c"send",
            c"wait_for_connection",
        ];
        names.map(|name| Offer::new(name, refuse_client)).into()
    },
    ..nothing_in(c"net_client")
};

fn refuse_client() -> Result<(), TextError> {
    let problem = "NeoCloud does not let apps reach other servers";
    Err(TextError(problem.to_owned()))
}

/// The same for every app.
pub struct Allowed;

impl Permissions for Allowed {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        let module = &*name_to_allow(module);
        // The first brings the client too, which is only there to say that it is refused.
        [
            database::FOLDER,
            "@lute/net",
            "@lute/net/client",
            "@lute/net/server",
        ]
        .contains(&module)
            || REACH_NOTHING.contains(&module)
    }

    fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        let module = name_to_allow(module);
        Err(format!("NeoCloud does not offer `{module}` to apps"))
    }
}

/// The files of an app, whose folder is `/`, and Lute's library and `@sqlx`, whose paths start with `@`.
pub struct FilesOfApp(pub Arc<App>);

/// The path from the folder of the app, for one that [`FilesOfApp::locate`] has made or that `require` has made of that.
fn path_in_app(path: &Path) -> Option<String> {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name.to_str()?),
            Component::RootDir | Component::CurDir => {}
            // `/..` is `/`, as for a system.
            Component::ParentDir => _ = names.pop(),
            Component::Prefix(_) => return None,
        }
    }
    Some(names.join("/"))
}

impl Files for FilesOfApp {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        if has_library_prefix(name) {
            return Some(name.to_owned());
        }
        if name.starts_with("~") {
            return None;
        }
        Some(Path::new("/").join(path_in_app(name)?))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            let of_library = library::find(path).map(|(file, _)| file.into());
            return of_library.or_else(|| Some(database::find(path)?.0.into()));
        }
        let path = path_in_app(path)?;
        self.0.files.get(&path)?;
        Some(Path::new("/").join(path))
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            return library::is_directory(path) || path == Path::new(database::FOLDER);
        }
        path_in_app(path).is_some_and(|path| self.0.files.is_directory(&path))
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let content = if has_library_prefix(file) {
            let of_library = library::find(file).map(|(_, source)| source);
            let source = of_library.or_else(|| Some(database::find(file)?.1));
            source.map(str::as_bytes)
        } else {
            path_in_app(file).and_then(|path| self.0.files.get(&path))
        };
        Ok(content.ok_or(io::ErrorKind::NotFound)?.to_vec())
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(database::is_native(file).then(|| NativeLibrary {
            path: file.to_owned(),
            module_to_allow: database::FOLDER.to_owned(),
            origin: file.display().to_string(),
        }))
    }

    /// Only for the one of [`Self::native_library`].
    fn load_native(&self, _library: &Path) -> Result<NativeModule, String> {
        // SAFETY: `neoc_module` has made it, and it is part of this program.
        unsafe { NativeModule::new(database::module()) }
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        let is_offered =
            library::is_offered(name, from) || database::FOLDER.strip_prefix('@') == Some(name);
        is_offered.then(|| format!("@{name}").into())
    }

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        library::module_to_allow(file.to_str()?)
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let mut folders = file.ancestors().skip(1);
        folders
            .find(|folder| neoc_packages::is_package(folder))
            .map(Path::to_owned)
    }
}
