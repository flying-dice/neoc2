mod coded;
mod files;
mod lute;
mod program;

use std::{env, error::Error, ffi::CString, fs, path::Path, process::ExitCode};

use luau_vm::{Module, Vm};

use crate::files::FilesAndLibrary;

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
    // Not `display()`, which replaces what is not UTF-8: that could be the path of another file.
    let path = file.as_os_str().as_encoded_bytes();
    // A path on the disk that starts with `@` gets `./` in front, or it would be one of the library.
    let start: &[u8] = if path.starts_with(b"@") { b"@./" } else { b"@" };
    let name = CString::new([start, path].concat())?;
    let mut vm = Vm::new()?;
    vm.add_require(FilesAndLibrary::new(), MODULES)?;
    vm.run(&name, &source)?;
    Ok(())
}
