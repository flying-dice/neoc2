mod files;
mod lute;

use std::{env, error::Error, ffi::CString, fs, path::Path, process::ExitCode};

use luau_vm::Vm;

use crate::files::FilesAndLibrary;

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
    let mut name = format!("@{}", file.display());
    if name.starts_with("@@") {
        name.insert_str(1, "./"); // Two of them are for the library.
    }
    let name = CString::new(name)?;
    let mut vm = Vm::new()?;
    vm.add_require(FilesAndLibrary::new()?, lute::MODULES)?;
    vm.run(&name, &source)?;
    Ok(())
}
