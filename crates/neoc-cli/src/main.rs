use std::{env, error::Error, ffi::CString, fs, path::Path, process::ExitCode};

use luau_vm::Vm;

mod install;

fn main() -> ExitCode {
    let mut arguments = env::args_os().skip(1).peekable();
    // A script with this name runs as `./install`.
    if arguments.next_if(|first| first == "install").is_some() {
        return install::run(arguments).unwrap_or_else(|error| {
            eprintln!("{error}");
            ExitCode::FAILURE
        });
    }
    let native = arguments.next_if(|first| first == "--no-native").is_none();
    let Some(file) = arguments.next() else {
        eprintln!("usage: neoc [--no-native] FILE\n       neoc install [--locked | PACKAGE]");
        return ExitCode::FAILURE;
    };
    if let Err(error) = run(Path::new(&file), native) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    // Returning, unlike `process::exit`, writes out what C still holds of the script's output.
    ExitCode::SUCCESS
}

fn run(file: &Path, native: bool) -> Result<(), Box<dyn Error>> {
    let source = fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    let name = CString::new(format!("@{}", file.display()))?;
    let mut vm = if native {
        Vm::new()?
    } else {
        Vm::without_native_code()?
    };
    vm.run(&name, &source)?;
    Ok(())
}
