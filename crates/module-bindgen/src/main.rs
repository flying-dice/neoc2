#![feature(rustc_private)]
extern crate rustc_driver;

use std::{
    env,
    error::Error,
    ffi::OsString,
    io::{Write, stdout},
    process::ExitCode,
};

/// `module-bindgen CRATE [RUSTC ARGUMENT ..]` prints the report of a compiled crate. With the
/// arguments, rustc must find the crate, `luau_vm`, and those that they use.
fn main() -> ExitCode {
    if let Err(error) = print_report() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn print_report() -> Result<(), Box<dyn Error>> {
    let arguments = env::args_os().skip(1).map(OsString::into_string);
    let arguments: Result<Vec<String>, OsString> = arguments.collect();
    let arguments = arguments.map_err(|other| format!("{other:?} is not Unicode"))?;
    let [crate_name, rustc_arguments @ ..] = &arguments[..] else {
        return Err("usage: module-bindgen CRATE [RUSTC ARGUMENT ..]".into());
    };
    let plan = module_bindgen::plan(crate_name, rustc_arguments)?;
    write!(stdout().lock(), "{plan}")?;
    Ok(())
}
