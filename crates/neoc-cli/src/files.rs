use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

use luau_vm::{Files, NativeLibrary, NativeModule, lock_input};
use neoc_disk::{Disk, MAX_SOURCE_SIZE, NativeOrigins, StartDirectory};

use crate::sources::Sources;

/// What a script must be allowed before `typeofModule("-")` reads stdin. It has the `stdin` of Rust in it.
const MODULE_FOR_INPUT: &str = "@rust/std/io";

/// The files on the disk, whose sources a question can show.
pub struct ScriptFiles {
    disk: Disk,
    /// Keeps the sources of scripts, so that a question can show the line of one. `None` if neoc cannot ask.
    sources: Option<Sources>,
}

impl ScriptFiles {
    pub fn new(
        start_directory: StartDirectory,
        sources: Option<Sources>,
        native_origins: NativeOrigins,
    ) -> Self {
        Self {
            disk: Disk::new(start_directory, native_origins),
            sources,
        }
    }

    /// For a VM that a script has created. neoc never asks there, so no question needs the sources.
    pub fn without_sources(start_directory: StartDirectory, native_origins: NativeOrigins) -> Self {
        Self::new(start_directory, None, native_origins)
    }

    pub fn disk(&self) -> &Disk {
        &self.disk
    }
}

impl Files for ScriptFiles {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.disk.locate(name)
    }

    fn current_directory(&self) -> Option<PathBuf> {
        self.disk.current_directory()
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.disk.name(file)
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        self.disk.real_path(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.disk.is_directory(path)
    }

    fn is_link(&self, path: &Path) -> bool {
        self.disk.is_link(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.disk.read(file)
    }

    fn note_source(&self, name: &Path, source: &[u8]) {
        if let Some(sources) = &self.sources {
            sources.add(name, source);
        }
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        self.disk.native_library(file)
    }

    fn native_needs(&self, library: &Path) -> Result<BTreeSet<String>, String> {
        self.disk.native_needs(library)
    }

    fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
        self.disk.load_native(library)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.disk.alias(name, from)
    }

    fn module_for_input(&self) -> Option<&'static str> {
        Some(MODULE_FOR_INPUT)
    }

    fn read_input(&self) -> io::Result<Vec<u8>> {
        let stdin = lock_input();
        let mut source = Vec::new();
        while let Some(part) = stdin.read()? {
            if (source.len() + part.len()) as u64 > MAX_SOURCE_SIZE {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            source.try_reserve(part.len())?;
            source.extend(part);
        }
        Ok(if source.contains(&0) {
            as_fgets_reads(&source)
        } else {
            source
        })
    }

    fn read_as_written(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.disk.read_as_written(path)
    }

    fn is_file_as_written(&self, path: &Path) -> bool {
        self.disk.is_file_as_written(path)
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        self.disk.outermost_configuration_folder(file)
    }
}

/// As in Lute, what is behind a zero byte is left out up to the end of the line, or of the 4095 bytes that C's `fgets` takes at once.
fn as_fgets_reads(source: &[u8]) -> Vec<u8> {
    let lines = source.split_inclusive(|byte| *byte == b'\n');
    let parts = lines.flat_map(|line| line.chunks(4095));
    parts
        .flat_map(|part| part.iter().copied().take_while(|byte| *byte != 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use luau_vm::Module;

    use super::*;
    use crate::packages;

    /// Or else nobody could allow it.
    #[test]
    fn the_input_has_a_permission_that_is_there() {
        let mut names = packages::MODULES.iter().flat_map(Module::names_to_allow);
        assert!(names.any(|name| name == MODULE_FOR_INPUT));
    }

    #[test]
    fn a_zero_byte_in_the_input_hides_the_rest_of_its_part() {
        assert_eq!(as_fgets_reads(b"a\0b\nc\n"), b"ac\n");
        let long = [&b"\0"[..], &[b'x'; 5000]].concat();
        assert_eq!(as_fgets_reads(&long), [b'x'; 5001 - 4095]);
    }
}
