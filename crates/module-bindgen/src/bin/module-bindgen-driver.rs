#![feature(rustc_private)]
extern crate rustc_driver;

use std::{
    env,
    error::Error,
    ffi::OsString,
    io::{Write, stdout},
    process::ExitCode,
};

use module_bindgen::plan::Plan;

const ISSUES: &str = "https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/issues";

/// `module-bindgen-driver CRATE [RUSTC ARGUMENT ..]` prints the report of a compiled crate. With `--types` before
/// its name it prints the Luau types instead, and with `--bindings` the bindings. With the arguments, rustc must
/// find the crate, `luau_vm`, and those that they use.
fn main() -> ExitCode {
    // If rustc crashes, it names what it was looking at, and where to report it: to us first.
    rustc_driver::install_ice_hook(ISSUES, |_| ());
    if let Err(error) = print_plan() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn print_plan() -> Result<(), Box<dyn Error>> {
    let arguments = env::args_os().skip(1).map(OsString::into_string);
    let arguments: Result<Vec<String>, OsString> = arguments.collect();
    let arguments = arguments.map_err(|other| format!("{other:?} is not Unicode"))?;
    let (print, arguments): (fn(&Plan) -> String, _) = match &arguments[..] {
        [first, others @ ..] if first == "--types" => (Plan::luau_types, others),
        [first, others @ ..] if first == "--bindings" => (Plan::bindings, others),
        all => (Plan::to_string, all),
    };
    let [crate_name, rustc_arguments @ ..] = arguments else {
        return Err(
            "usage: module-bindgen-driver [--types | --bindings] CRATE [RUSTC ARGUMENT ..]".into(),
        );
    };
    let plan = module_bindgen::plan(crate_name, rustc_arguments)?;
    stdout().lock().write_all(print(&plan).as_bytes())?;
    Ok(())
}
