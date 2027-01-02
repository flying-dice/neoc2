#![feature(rustc_private)]
extern crate rustc_driver;

use std::{
    env,
    error::Error,
    ffi::OsString,
    fs,
    io::{Write, stdout},
    path::Path,
    process::ExitCode,
};

use module_bindgen::{LeftOut, NativePlan, cargo::NEXT_SYSTEM, plan::Plan};
use tempfile::TempDir;

const ISSUES: &str = "https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues";

/// `module-bindgen-driver CRATE [RUSTC ARGUMENT ..]` prints the report of a compiled crate. With `--types` before
/// its name it prints the Luau types instead, and with `--bindings` the bindings. With `--native FOLDER` it prints
/// nothing, and writes a native module into the folder, for several systems if the arguments of each are
/// separated by `--next-system`. `--parts FOLDER` writes what `neoc-build` makes an author's library of instead. `--left-out FILE` after the folder names a file with what the package's
/// `metadata.module-bindgen` has, as JSON, which the module then leaves out. With the arguments, rustc must find the crate, `luau_vm`,
/// and those that they use, and for a native module `neoc_module`.
fn main() -> ExitCode {
    // If rustc crashes, it names what it was looking at, and where to report it: to us first.
    rustc_driver::install_ice_hook(ISSUES, |_| ());
    if let Err(error) = run() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> Result<(), Box<dyn Error>> {
    let arguments = env::args_os().skip(1).map(OsString::into_string);
    let arguments: Result<Vec<String>, OsString> = arguments.collect();
    let arguments = arguments.map_err(|other| format!("{other:?} is not Unicode"))?;
    if let [first, folder, others @ ..] = &arguments[..]
        && (first == "--native" || first == "--parts")
    {
        let (left_out, others) = match others {
            [option, file, others @ ..] if option == "--left-out" => (read_left_out(file)?, others),
            all => (LeftOut::default(), all),
        };
        if let [crate_name, rustc_arguments @ ..] = others {
            let folder = Path::new(folder);
            let files = if first == "--parts" {
                NativePlan::parts
            } else {
                NativePlan::files
            };
            return write_native_module(folder, crate_name, rustc_arguments, &left_out, files);
        }
    }
    let (print, arguments): (fn(&Plan) -> String, _) = match &arguments[..] {
        [first, others @ ..] if first == "--types" => (Plan::luau_types, others),
        [first, others @ ..] if first == "--bindings" => (Plan::bindings, others),
        all => (Plan::to_string, all),
    };
    let [crate_name, rustc_arguments @ ..] = arguments else {
        return Err(
            "usage: module-bindgen-driver [--types | --bindings | (--native | --parts) FOLDER [--left-out FILE]] CRATE [RUSTC ARGUMENT ..]"
                .into(),
        );
    };
    let plan = module_bindgen::plan(crate_name, rustc_arguments)?;
    stdout().lock().write_all(print(&plan).as_bytes())?;
    Ok(())
}

fn read_left_out(file: &str) -> Result<LeftOut, Box<dyn Error>> {
    let metadata = serde_json::from_str(&fs::read_to_string(file)?)?;
    Ok(LeftOut::from_metadata(&metadata)?)
}

/// Writes the three files only once all of them are planned, and replaces the old ones only once all are written.
fn write_native_module(
    folder: &Path,
    crate_name: &str,
    rustc_arguments: &[String],
    left_out: &LeftOut,
    files: fn(&NativePlan) -> [(&'static str, String); 3],
) -> Result<(), Box<dyn Error>> {
    let systems: Vec<_> = rustc_arguments
        .split(|argument| argument == NEXT_SYSTEM)
        .collect();
    let plan = module_bindgen::native_plan(crate_name, &systems, left_out)?;
    let cannot_write = |file: &Path, error| format!("cannot write {}: {error}", file.display());
    // Inside the folder, so that the files only have to be renamed.
    let new = TempDir::new_in(folder).map_err(|error| cannot_write(folder, error))?;
    let files = files(&plan);
    for (name, text) in &files {
        fs::write(new.path().join(name), text)
            .map_err(|error| cannot_write(&folder.join(name), error))?;
    }
    for (name, _) in &files {
        let file = folder.join(name);
        fs::rename(new.path().join(name), &file).map_err(|error| cannot_write(&file, error))?;
    }
    let report = folder.join(NativePlan::REPORT);
    eprintln!(
        "functions of `{crate_name}` in the native module: {}, not in it: {}. {} says why.",
        plan.offered_functions(),
        plan.left_out_functions(),
        report.display()
    );
    Ok(())
}
