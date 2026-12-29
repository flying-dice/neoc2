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

use module_bindgen::plan::Plan;

const ISSUES: &str = "https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues";

/// `module-bindgen-driver CRATE [RUSTC ARGUMENT ..]` prints the report of a compiled crate. With `--types` before
/// its name it prints the Luau types instead, and with `--bindings` the bindings. With `--native FOLDER` it prints
/// nothing, and writes a native module into the folder. With the arguments, rustc must find the crate, `luau_vm`,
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
    if let [first, folder, crate_name, rustc_arguments @ ..] = &arguments[..]
        && first == "--native"
    {
        return write_native_module(Path::new(folder), crate_name, rustc_arguments);
    }
    let (print, arguments): (fn(&Plan) -> String, _) = match &arguments[..] {
        [first, others @ ..] if first == "--types" => (Plan::luau_types, others),
        [first, others @ ..] if first == "--bindings" => (Plan::bindings, others),
        all => (Plan::to_string, all),
    };
    let [crate_name, rustc_arguments @ ..] = arguments else {
        return Err(
            "usage: module-bindgen-driver [--types | --bindings | --native FOLDER] CRATE [RUSTC ARGUMENT ..]"
                .into(),
        );
    };
    let plan = module_bindgen::plan(crate_name, rustc_arguments)?;
    stdout().lock().write_all(print(&plan).as_bytes())?;
    Ok(())
}

/// Writes the three files only once all of them are planned.
fn write_native_module(
    folder: &Path,
    crate_name: &str,
    rustc_arguments: &[String],
) -> Result<(), Box<dyn Error>> {
    let plan = module_bindgen::native_plan(crate_name, rustc_arguments)?;
    for (name, text) in plan.files() {
        let file = folder.join(name);
        fs::write(&file, text)
            .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
    }
    let report = folder.join(module_bindgen::NativePlan::REPORT);
    eprintln!(
        "functions of `{crate_name}` in the native module: {}, not in it: {}. {} says why.",
        plan.offered_functions(),
        plan.left_out_functions(),
        report.display()
    );
    Ok(())
}
