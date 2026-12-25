//! A program that runs `main.luau` with the bindings of a crate, as a developer would write it.

use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

mod bindings;

/// The scripts have no other files.
struct NoFiles;

impl luau_vm::Files for NoFiles {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(name.to_owned())
    }
    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }
    fn real_path(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    fn is_directory(&self, _: &Path) -> bool {
        false
    }
    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(io::ErrorKind::NotFound.into())
    }
    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut vm = luau_vm::Vm::new()?;
    vm.add_require(NoFiles, &[bindings::MODULE], luau_vm::Permissions::everything())?;
    vm.run(c"@main.luau", &fs::read("main.luau")?)?;
    Ok(())
}
