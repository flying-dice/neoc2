use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use luau_vm::{Files, NativeLibrary, NativeModule};
use lute_library::files::{Library, has_library_prefix};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};

use crate::{packages::Packages, sources::Sources, stdio};

/// The files on the disk, and Lute's library if it is selected, whose paths start with `@`.
pub struct FilesAndLibrary {
    disk: Disk,
    library: Library,
    /// Keeps the sources of scripts, so that a question can show the line of one. `None` if neoc cannot ask.
    sources: Option<Sources>,
}

impl FilesAndLibrary {
    pub fn new(
        start_directory: StartDirectory,
        packages: Packages,
        sources: Option<Sources>,
        native_origins: NativeOrigins,
    ) -> Self {
        Self {
            disk: Disk::new(start_directory, native_origins),
            library: packages.library(),
            sources,
        }
    }

    /// For a VM from `vm.create`. neoc never asks there, so no question needs the sources.
    pub fn without_sources(
        start_directory: StartDirectory,
        packages: Packages,
        native_origins: NativeOrigins,
    ) -> Self {
        Self::new(start_directory, packages, None, native_origins)
    }

    pub fn disk(&self) -> &Disk {
        &self.disk
    }
}

impl Files for FilesAndLibrary {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        if has_library_prefix(name) {
            return Some(name.to_owned());
        }
        self.disk.locate(name)
    }

    fn current_directory(&self) -> Option<PathBuf> {
        self.disk.current_directory()
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.disk.name(file)
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        if has_library_prefix(path) {
            // On Windows the path asked for can have a `\` in it.
            self.library.find(path).map(|(file, _)| file.into())
        } else {
            self.disk.real_path(path)
        }
    }

    fn is_directory(&self, path: &Path) -> bool {
        if has_library_prefix(path) {
            self.library.is_directory(path)
        } else {
            self.disk.is_directory(path)
        }
    }

    fn is_link(&self, path: &Path) -> bool {
        !has_library_prefix(path) && self.disk.is_link(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        if has_library_prefix(file) {
            let (_, source) = self.library.find(file).ok_or(io::ErrorKind::NotFound)?;
            Ok(source.into())
        } else {
            self.disk.read(file)
        }
    }

    fn note_source(&self, name: &Path, source: &[u8]) {
        if let Some(sources) = &self.sources {
            sources.add(name, source);
        }
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        if has_library_prefix(file) {
            return Ok(None);
        }
        self.disk.native_library(file)
    }

    fn native_needs(&self, library: &Path) -> Result<BTreeSet<String>, String> {
        self.disk.native_needs(library)
    }

    fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
        self.disk.load_native(library)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.library
            .offers_alias(name, from)
            .then(|| format!("@{name}").into())
    }

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        self.library.module_to_allow(file.to_str()?)
    }

    fn read_as_written(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.disk.read_as_written(path)
    }

    fn is_file_as_written(&self, path: &Path) -> bool {
        self.disk.is_file_as_written(path)
    }

    fn module_for_input(&self) -> Option<&'static str> {
        self.library.is_offered.then_some("@lute/io")
    }

    fn read_input(&self) -> io::Result<Vec<u8>> {
        stdio::read_source()
    }

    fn library_with_types(&self) -> &'static [(&'static str, &'static str)] {
        self.library.with_types()
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        self.disk.outermost_configuration_folder(file)
    }
}
