//! `module-bindgen CRATE` prints the report of a crate that the package in this folder uses,
//! `module-bindgen --types CRATE` its Luau types, and `module-bindgen --bindings CRATE` its bindings.
//! `module-bindgen --native FOLDER CRATE` writes a native module of it into the folder.
//!
//! The driver does the work. It does not start without rustc's libraries, so this program, which needs
//! none of them, finds them for it.

mod cargo;

use std::{
    env,
    error::Error,
    io::Write,
    iter,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use tempfile::NamedTempFile;

/// Where rustc has its libraries, and where the system looks for those of a program. On macOS, cargo takes the
/// fallback too: `DYLD_LIBRARY_PATH` would also replace the system's own libraries.
const LIBRARIES: (&str, &str) = if cfg!(windows) {
    ("bin", "PATH")
} else if cfg!(target_os = "macos") {
    ("lib", "DYLD_FALLBACK_LIBRARY_PATH")
} else {
    ("lib", "LD_LIBRARY_PATH")
};

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}

fn run() -> Result<ExitCode, Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1).peekable();
    let usage = "usage: module-bindgen [--types | --bindings | --native FOLDER] CRATE";
    let mut format = Vec::new();
    if let Some(option) =
        arguments.next_if(|argument| argument == "--types" || argument == "--bindings")
    {
        format.push(option);
    } else if let Some(option) = arguments.next_if(|argument| argument == "--native") {
        let folder = arguments.next().ok_or(usage)?;
        // Found out before cargo builds all the crates.
        if !Path::new(&folder).is_dir() {
            return Err(format!("`{}` is not a folder", folder.display()).into());
        }
        format.extend([option, folder]);
    }
    let (Some(crate_name), None) = (arguments.next(), arguments.next()) else {
        return Err(usage.into());
    };
    let folder = Path::new(".");
    refuse_another_rustc(folder)?;
    // In a file, because there can be more of them than a command line takes. rustc only takes its path as text,
    // so the system's folder for such files must have a name in Unicode.
    let mut rustc_arguments = NamedTempFile::new()?;
    let lines = cargo::rustc_arguments(folder)?.join("\n");
    rustc_arguments.write_all(lines.as_bytes())?;
    let status = driver(folder)?
        .args(format)
        // As in Rust source, where the crate of the package `my-shop` is `my_shop`.
        .arg(crate_name.to_string_lossy().replace('-', "_"))
        .arg(format!("@{}", rustc_arguments.path().display()))
        .status()
        .map_err(|error| {
            format!("module-bindgen-driver, which belongs beside module-bindgen, does not start: {error}")
        })?;
    match status.code() {
        Some(0) => Ok(ExitCode::SUCCESS),
        // The driver has said why.
        Some(1) => Ok(ExitCode::FAILURE),
        _ => Err(format!("module-bindgen-driver ended with {status}").into()),
    }
}

fn refuse_another_rustc(folder: &Path) -> Result<(), Box<dyn Error>> {
    let here = [
        cargo::ask_rustc(folder, "--version")?,
        cargo::ask_rustc(folder, "--print=host-tuple")?,
    ];
    let of_the_driver = [env!("RUSTC_OF_THE_DRIVER"), env!("SYSTEM")];
    if here == of_the_driver {
        return Ok(());
    }
    let [here, of_the_driver] = [here.join(" for "), of_the_driver.join(" for ")];
    Err(format!(
        "this folder has {here}, but module-bindgen was built with {of_the_driver}: \
         use that one here, or install module-bindgen again with the one of this folder"
    )
    .into())
}

/// The driver is beside this program, and gets rustc's libraries before all others.
fn driver(folder: &Path) -> Result<Command, Box<dyn Error>> {
    let (subfolder, variable) = LIBRARIES;
    let libraries = PathBuf::from(cargo::ask_rustc(folder, "--print=sysroot")?).join(subfolder);
    let others = env::var_os(variable);
    let others = others.iter().flat_map(env::split_paths);
    let folders = env::join_paths(iter::once(libraries).chain(others))?;
    let name = format!("module-bindgen-driver{}", env::consts::EXE_SUFFIX);
    let mut driver = Command::new(env::current_exe()?.with_file_name(name));
    driver.env(variable, folders);
    Ok(driver)
}
