//! `module-bindgen CRATE` prints the report of a crate that the package in this folder uses.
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
    process::{Command, ExitCode, Stdio},
};

use tempfile::NamedTempFile;

/// Where rustc has its libraries, and where the system looks for those of a program.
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
    let mut arguments = env::args_os().skip(1);
    let (Some(crate_name), None) = (arguments.next(), arguments.next()) else {
        return Err("usage: module-bindgen CRATE".into());
    };
    refuse_another_rustc()?;
    // In a file, because there can be more of them than a command line takes.
    let mut rustc_arguments = NamedTempFile::new()?;
    let lines = cargo::rustc_arguments(Path::new("."))?.join("\n");
    rustc_arguments.write_all(lines.as_bytes())?;
    let status = driver()?
        // As in Rust source, where the crate of the package `my-shop` is `my_shop`.
        .arg(crate_name.to_string_lossy().replace('-', "_"))
        .arg(format!("@{}", rustc_arguments.path().display()))
        .status()?;
    match status.code() {
        Some(0) => Ok(ExitCode::SUCCESS),
        // The driver has said why.
        Some(1) => Ok(ExitCode::FAILURE),
        _ => Err(format!("module-bindgen-driver ended with {status}").into()),
    }
}

fn refuse_another_rustc() -> Result<(), Box<dyn Error>> {
    let here = [ask_rustc("--version")?, ask_rustc("--print=host-tuple")?];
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
fn driver() -> Result<Command, Box<dyn Error>> {
    let (folder, variable) = LIBRARIES;
    let libraries = PathBuf::from(ask_rustc("--print=sysroot")?).join(folder);
    let others = env::var_os(variable);
    let others = others.iter().flat_map(env::split_paths);
    let folders = env::join_paths(iter::once(libraries).chain(others))?;
    let name = format!("module-bindgen-driver{}", env::consts::EXE_SUFFIX);
    let mut driver = Command::new(env::current_exe()?.with_file_name(name));
    driver.env(variable, folders);
    Ok(driver)
}

/// The rustc with which cargo builds the crates of this folder. Cargo also takes one from its settings, but
/// has no stable way to say which. `RUSTC` comes before that, for cargo too.
fn ask_rustc(question: &str) -> Result<String, Box<dyn Error>> {
    let mut rustc = Command::new(env::var_os("RUSTC").unwrap_or("rustc".into()));
    let output = rustc.arg(question).stderr(Stdio::inherit()).output();
    let output = output.map_err(|error| format!("{rustc:?} does not start: {error}"))?;
    if !output.status.success() {
        return Err(format!("{rustc:?} ended with {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}
