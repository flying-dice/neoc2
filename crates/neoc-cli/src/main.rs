mod coded;
mod files;
mod lute;
mod program;

use std::{
    env,
    error::Error,
    ffi::CString,
    fs, io,
    path::{self, Component, Path, PathBuf},
    process::ExitCode,
};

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
    let path = resolve_script_path_for_require(file)?;
    // Not `display()`, which replaces what is not UTF-8: that could be the path of another file.
    let path = path.as_os_str().as_encoded_bytes();
    // A path on the disk that starts with `@` gets `./` in front, or it would be one of the library.
    let start: &[u8] = if path.starts_with(b"@") { b"@./" } else { b"@" };
    let name = CString::new([start, path].concat())?;
    let mut vm = Vm::new()?;
    vm.add_require(FilesAndLibrary::new(), MODULES)?;
    vm.run(&name, &source)?;
    Ok(())
}

/// The path of an existing file, in a form where `require` finds the files next to it.
///
/// `require` resolves `..` and drives from the text alone, while the system also knows links and the
/// current directory of each drive. So this lets the system resolve two kinds of path first, and leaves
/// all others as they are:
/// - except on Windows, with a `..` after a name, up to the last `..`. Links after that stay.
/// - on Windows, relative to the current directory of a drive, such as `C:main.luau`.
fn resolve_script_path_for_require(file: &Path) -> io::Result<PathBuf> {
    let resolved = if cfg!(windows) {
        resolve_drive(file)?
    } else {
        resolve_dots(file)?
    };
    let Some(resolved) = resolved else {
        return Ok(file.into());
    };
    let current_directory = env::current_dir().unwrap_or_default();
    let shorter = resolved.strip_prefix(current_directory).map(Path::to_owned);
    Ok(shorter.unwrap_or(resolved))
}

/// For Windows, which resolves `..` from the text too. `None` if there is nothing to resolve.
fn resolve_drive(file: &Path) -> io::Result<Option<PathBuf>> {
    let has_drive = matches!(file.components().next(), Some(Component::Prefix(_)));
    if !has_drive || file.has_root() {
        return Ok(None);
    }
    path::absolute(file).map(Some)
}

/// For other systems, where a `..` after a link leads out of the folder behind it. `None` if there is
/// nothing to resolve.
fn resolve_dots(file: &Path) -> io::Result<Option<PathBuf>> {
    let parts: Vec<Component> = file.components().collect();
    let last_dots = parts.iter().rposition(|part| *part == Component::ParentDir);
    let (to_resolve, rest) = parts.split_at(last_dots.map_or(0, |last| last + 1));
    let is_name = |part: &Component| matches!(part, Component::Normal(_));
    if !to_resolve.iter().any(is_name) {
        return Ok(None);
    }
    let folder: PathBuf = to_resolve.iter().collect();
    let rest: PathBuf = rest.iter().collect();
    Ok(Some(folder.canonicalize()?.join(rest)))
}
