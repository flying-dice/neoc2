use std::{
    env,
    error::Error,
    io::{Write, stdout},
    process::ExitCode,
};

/// `module-bindgen CRATE.json [OTHER.json ..] [-- RUSTC ARGUMENT ..]` prints the report of the first
/// crate. The other files are of the crates that it takes items from, or whose types it uses. With the
/// arguments, rustc must find the crate and those that it uses.
fn main() -> ExitCode {
    if let Err(error) = print_report() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn print_report() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1);
    let files: Vec<_> = arguments.by_ref().take_while(|file| file != "--").collect();
    let rustc_arguments: Vec<_> = arguments.collect();
    let plan = module_bindgen::plan(&files, &rustc_arguments)?;
    write!(stdout().lock(), "{plan}")?;
    Ok(())
}
