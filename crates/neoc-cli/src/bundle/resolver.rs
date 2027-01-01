//! Finds the file that a `require` leads to, with the `require` that scripts have. So a bundle is made by the same rules by which it
//! runs. No module runs for this. A `.config.luau` with aliases does, as it would for a script: in a VM of its own, which has
//! no modules.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    io,
    path::{Path, PathBuf},
    rc::Rc,
};

use luau_vm::{Everything, Files, NativeLibrary, Vm};

pub struct Resolver {
    vm: Vm,
    seen: Rc<RefCell<Seen>>,
}

/// What a `require` leads to.
pub struct Found {
    pub file: PathBuf,
    /// Those that were read on the way there, with what is in them.
    pub configurations: BTreeMap<PathBuf, Vec<u8>>,
}

/// What `require` has asked for, until it had the module.
#[derive(Default)]
struct Seen {
    /// For each file that is there, by its real path, the first path that led to it.
    paths: BTreeMap<PathBuf, PathBuf>,
    configurations: BTreeMap<PathBuf, Vec<u8>>,
    module: Option<PathBuf>,
    /// Why the module is a native one.
    native: Option<String>,
}

impl Resolver {
    pub fn new(files: impl Files + 'static) -> Result<Self, String> {
        let seen = Rc::<RefCell<Seen>>::default();
        let mut vm = Vm::without_native_code()?;
        let watched = Watched {
            files,
            seen: Rc::clone(&seen),
        };
        // No module is loaded, so there is nothing to refuse.
        vm.add_require(watched, &[], Everything)?;
        Ok(Self { vm, seen })
    }

    /// The module that the script with the name `from` gets for `path`. It is an error if that is a native one, or if a file on the way is
    /// found by a link: a bundle has none, and such a file would be there under another name.
    pub fn resolve(&mut self, from: &Path, path: &str) -> Result<Found, String> {
        drop(self.seen.take());
        let name = [b"@", from.as_os_str().as_encoded_bytes()].concat();
        let name = CString::new(name).map_err(|error| error.to_string())?;
        let result = self
            .vm
            .run_with_arguments(&name, b"require(...)", &[path.as_bytes()]);
        let seen = self.seen.take();
        if let Some(reason) = seen.native {
            return Err(reason);
        }
        result?;
        let file = seen.module.ok_or("it leads to no file")?;
        for real_path in seen.configurations.keys().chain([&file]) {
            if let Some(path) = seen.paths.get(real_path)
                && path != real_path
            {
                return Err(format!(
                    "{} is a link, or the file has another name in upper and lower case: {}",
                    path.display(),
                    real_path.display()
                ));
            }
        }
        Ok(Found {
            file,
            configurations: seen.configurations,
        })
    }

    /// Compiles the source and runs nothing of it. The error has the name and the line.
    pub fn check(&mut self, name: &str, source: &[u8]) -> Result<(), String> {
        let name = CString::new(format!("={name}")).map_err(|error| error.to_string())?;
        // All that is behind the `return` is compiled too. It adds no line.
        self.vm.run(&name, &[b"do return end ", source].concat())
    }
}

/// The files of the host, which also remembers what `require` wants of them.
struct Watched<F> {
    files: F,
    seen: Rc<RefCell<Seen>>,
}

impl<F: Files> Files for Watched<F> {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.files.locate(name)
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.files.name(file)
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        let real_path = self.files.real_path(file)?;
        let paths = &mut self.seen.borrow_mut().paths;
        paths
            .entry(real_path.clone())
            .or_insert_with(|| file.to_owned());
        Some(real_path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.files.is_directory(path)
    }

    /// Of the module itself, this only gives a stand-in. All that comes before it is a configuration.
    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let seen = &mut *self.seen.borrow_mut();
        if seen.module.as_deref() == Some(file) {
            return Ok(b"return nil".to_vec());
        }
        let source = self.files.read(file)?;
        seen.configurations.insert(file.to_owned(), source.clone());
        Ok(source)
    }

    /// `require` asks this once it has found the module, right before it reads that.
    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        let seen = &mut *self.seen.borrow_mut();
        seen.module = Some(file.to_owned());
        let reason = match self.files.native_library(file) {
            Ok(None) => return Ok(None),
            Ok(Some(library)) => format!("`{}` is a native module", library.module_to_allow),
            Err(reason) => format!("it is a native module, and {reason}"),
        };
        let reason =
            format!("{reason}. Only Luau files and data can be in a bundle or a built program");
        seen.native = Some(reason.clone());
        Err(reason)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.files.alias(name, from)
    }

    fn has_bare_packages(&self) -> bool {
        self.files.has_bare_packages()
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        self.files.outermost_configuration_folder(file)
    }
}

/// The modules that the disk does not have, because they are made from data: each has the path of its file and a suffix.
pub struct ProjectFiles<F> {
    pub disk: F,
    pub assets: BTreeSet<PathBuf>,
}

impl<F: Files> Files for ProjectFiles<F> {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.disk.locate(name)
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.disk.name(file)
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        if self.assets.contains(file) {
            return Some(file.to_owned());
        }
        self.disk.real_path(file)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.disk.is_directory(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.disk.read(file)
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        if self.assets.contains(file) {
            return Ok(None);
        }
        self.disk.native_library(file)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.disk.alias(name, from)
    }

    fn has_bare_packages(&self) -> bool {
        self.disk.has_bare_packages()
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        self.disk.outermost_configuration_folder(file)
    }
}
