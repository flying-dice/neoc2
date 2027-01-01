//! Finds the file that a `require` leads to, with the `require` that scripts have. So a bundle is made by the same rules by which it
//! runs. No module runs for this. A `.config.luau` with aliases does, as it would for a script: in a VM of its own, which has
//! no modules.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    ffi::CString,
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
};

use luau_vm::{Everything, Files, NativeLibrary, Vm};

use super::{MAX_FILE_SIZE, read_within};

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
    /// The configuration that is too large. `require` does not say so, and a search for all configurations ignores its error.
    too_large: Option<String>,
    /// If it is there, no configuration outside of this folder is read, so none of them runs.
    root: Option<PathBuf>,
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
        let (result, seen) = self.look(from, path, None)?;
        if let Some(reason) = seen.native {
            return Err(reason);
        }
        result?;
        let file = seen.module.ok_or("it leads to no file")?;
        for real_path in seen.configurations.keys().chain([&file]) {
            expect_no_link(&seen.paths, real_path)?;
        }
        Ok(Found {
            file,
            configurations: seen.configurations,
        })
    }

    /// All configurations in the folder `root` that a `require` of this script can read, whatever alias it asks for.
    pub fn configurations(
        &mut self,
        from: &Path,
        root: &Path,
    ) -> Result<BTreeMap<PathBuf, Vec<u8>>, String> {
        // No configuration can have an alias with this name, so `require` looks into each of them, and then fails.
        let (_, seen) = self.look(from, "@?", Some(root))?;
        for real_path in seen.configurations.keys() {
            expect_no_link(&seen.paths, real_path)?;
        }
        Ok(seen.configurations)
    }

    /// What `require` says, and what it has asked for. With a `root`, it reads no configuration outside of that folder. It is an error
    /// if a configuration is too large, whatever `require` says.
    fn look(
        &mut self,
        from: &Path,
        path: &str,
        root: Option<&Path>,
    ) -> Result<(Result<(), luau_vm::Error>, Seen), String> {
        *self.seen.borrow_mut() = Seen {
            root: root.map(Path::to_owned),
            ..Seen::default()
        };
        let name = [b"@", from.as_os_str().as_encoded_bytes()].concat();
        let name = CString::new(name).map_err(|error| error.to_string())?;
        let result = self
            .vm
            .run_with_arguments(&name, b"require(...)", &[path.as_bytes()]);
        let mut seen = self.seen.take();
        match seen.too_large.take() {
            Some(problem) => Err(problem),
            None => Ok((result, seen)),
        }
    }

    /// Compiles the source and runs nothing of it. The error has the name and the line.
    pub fn check(&mut self, name: &str, source: &[u8]) -> Result<(), String> {
        let name = CString::new(format!("={name}")).map_err(|error| error.to_string())?;
        self.vm.check(&name, source)
    }
}

/// `paths` are those of [`Seen`].
fn expect_no_link(paths: &BTreeMap<PathBuf, PathBuf>, real_path: &Path) -> Result<(), String> {
    match paths.get(real_path) {
        Some(path) if path != real_path => Err(format!(
            "{} is a link, or the file has another name in upper and lower case: {}",
            path.display(),
            real_path.display()
        )),
        _ => Ok(()),
    }
}

/// Fails if a library takes the place of this file, which must be a path without links.
pub fn expect_not_native(files: &impl Files, file: &Path) -> Result<(), String> {
    let reason = match files.native_library(file) {
        Ok(None) => return Ok(()),
        Ok(Some(library)) => format!("`{}` is a native module", library.module_to_allow),
        Err(reason) => format!("it is a native module, and {reason}"),
    };
    Err(format!(
        "{reason}. Only Luau files and data can be in a bundle or a built program"
    ))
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
        let source = self.files.read(file).inspect_err(|error| {
            if error.kind() == io::ErrorKind::FileTooLarge {
                let file = file.display();
                seen.too_large = Some(format!("{file}: it is larger than {MAX_FILE_SIZE} bytes"));
            }
        })?;
        seen.configurations.insert(file.to_owned(), source.clone());
        Ok(source)
    }

    /// `require` asks this once it has found the module, right before it reads that.
    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        let seen = &mut *self.seen.borrow_mut();
        seen.module = Some(file.to_owned());
        seen.native = expect_not_native(&self.files, file).err();
        seen.native.clone().map_or(Ok(None), Err)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.files.alias(name, from)
    }

    fn has_bare_packages(&self) -> bool {
        self.files.has_bare_packages()
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let folder = self.files.outermost_configuration_folder(file);
        let Some(root) = self.seen.borrow().root.clone() else {
            return folder;
        };
        // Of a package in the root, the inner one counts. The root can also be in a package.
        folder
            .filter(|folder| folder.starts_with(&root))
            .or(Some(root))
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

    /// Not by the disk, which takes far larger files than a bundle does. Only configurations are read here.
    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        read_within(MAX_FILE_SIZE, Vec::new(), fs::File::open(file)?)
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

#[cfg(test)]
mod tests {
    use neoc_disk::{Disk, NativeOrigins, StartDirectory};

    use super::*;

    fn project_files() -> ProjectFiles<Disk> {
        let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
        ProjectFiles {
            disk: disk.with_bare_packages(),
            assets: BTreeSet::new(),
        }
    }

    #[test]
    fn all_of_a_source_is_compiled_and_nothing_runs() {
        let mut resolver = Resolver::new(project_files()).unwrap();
        assert_eq!(resolver.check("main.luau", b"error('it ran')"), Ok(()));
        // The syntax is right, but a function has no room for so many arguments.
        let source = format!("\nprint({})", ["1"; 300].join(", "));
        let problem = resolver.check("main.luau", source.as_bytes()).unwrap_err();
        assert!(problem.contains("main.luau:2: "), "{problem}");
        assert!(problem.contains("registers"), "{problem}");
    }

    #[test]
    fn a_configuration_that_is_too_large_is_told() {
        for name in [".luaurc", ".config.luau"] {
            let folder = tempfile::tempdir().unwrap();
            let root = fs::canonicalize(folder.path()).unwrap();
            let main = root.join("main.luau");
            fs::write(&main, "").unwrap();
            let large = fs::File::create(root.join(name)).unwrap();
            large.set_len(MAX_FILE_SIZE as u64 + 1).unwrap();
            let error = project_files().read(&root.join(name)).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::FileTooLarge);
            let mut resolver = Resolver::new(project_files()).unwrap();
            for problem in [
                resolver.resolve(&main, "@lib/a").err().unwrap(),
                resolver.configurations(&main, &root).unwrap_err(),
            ] {
                let expected = format!("{name}: it is larger than {MAX_FILE_SIZE} bytes");
                assert!(problem.ends_with(&expected), "{problem}");
            }
        }
    }

    /// `configurations` gives all that was read, and only what is read can run.
    #[test]
    fn no_configuration_outside_of_the_root_or_the_package_is_read() {
        const PACKAGE: &str = "shop/neoc_packages/github.com/example/pears@v1.2.0";

        let folder = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(folder.path()).unwrap();
        // Joined name by name, because Windows takes no `/` in such a path.
        let at = |path: &str| top.join(path.split('/').collect::<PathBuf>());
        let outside = "return { luau = { aliases = { up = './shop' } } }";
        for (path, content) in [
            (".config.luau", outside),
            ("shop/.luaurc", "{}"),
            ("shop/src/.luaurc", "{}"),
            ("shop/src/main.luau", ""),
            ("shop/other.luau", ""),
            (&*format!("{PACKAGE}/.luaurc"), "{}"),
            (&*format!("{PACKAGE}/pears/.luaurc"), "{}"),
            (&*format!("{PACKAGE}/pears/seeds.luau"), ""),
        ] {
            fs::create_dir_all(at(path).parent().unwrap()).unwrap();
            fs::write(at(path), content).unwrap();
        }
        let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
        let mut resolver = Resolver::new(disk.with_bare_packages()).unwrap();
        let main = at("shop/src/main.luau");
        let seeds = at(&format!("{PACKAGE}/pears/seeds.luau"));
        let outer = at(&format!("{PACKAGE}/.luaurc"));
        let inner = at(&format!("{PACKAGE}/pears/.luaurc"));
        for (script, root, expected) in [
            (
                &main,
                at("shop"),
                vec![at("shop/.luaurc"), at("shop/src/.luaurc")],
            ),
            (&seeds, at("shop"), vec![outer, inner.clone()]),
            // The package is around the root here.
            (&seeds, at(&format!("{PACKAGE}/pears")), vec![inner]),
        ] {
            let found = resolver.configurations(script, &root).unwrap();
            assert_eq!(Vec::from_iter(found.into_keys()), expected);
        }
        // A constant alias still finds what is outside, so that the user is told.
        let found = resolver.resolve(&main, "@up/other").unwrap();
        assert!(found.configurations.contains_key(&at(".config.luau")));
    }
}
