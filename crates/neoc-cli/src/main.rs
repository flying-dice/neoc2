use std::{env, error::Error, ffi::CString, fs, path::Path, process::ExitCode};

use luau_vm::Vm;

fn main() -> ExitCode {
    let Some(file) = env::args_os().nth(1) else {
        eprintln!("usage: neoc FILE");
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
    let name = CString::new(format!("@{}", file.display()))?;
    Vm::new()?.run(&name, &source)?;
    Ok(())
}
