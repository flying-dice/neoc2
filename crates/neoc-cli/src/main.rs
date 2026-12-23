mod coded;
mod files;
mod lute;
mod program;

use std::{env, error::Error, ffi::CString, fs, path::Path, process::ExitCode};

use luau_vm::{Files, Module, Vm};

use crate::files::{FilesAndLibrary, path_of_script};

const MODULES: &[Module] = &[lute::MODULE, program::MODULE];

fn main() -> ExitCode {
    let Some(file) = env::args_os().nth(1) else {
        eprintln!("usage: neoc FILE [ARGUMENTS]");
        return ExitCode::FAILURE;
    };
    if let Err(error) = run(Path::new(&file)) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    ExitCode::SUCCESS
}

fn run(file: &Path) -> Result<(), Box<dyn Error>> {
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let files = FilesAndLibrary::new();
    let name = files.name(&path_of_script(file));
    let name = [b"@", name.as_os_str().as_encoded_bytes()].concat();
    let name = CString::new(name)?;
    let mut vm = Vm::new()?;
    vm.add_require(files, MODULES)?;
    vm.run(&name, &source)?;
    Ok(())
}
