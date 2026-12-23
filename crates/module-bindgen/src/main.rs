use std::{
    env,
    error::Error,
    io::{Write, stdout},
    path::PathBuf,
};

/// `module-bindgen CRATE.json [OTHER.json ..]` prints the report of the first crate. The others are
/// those that it takes items from, or whose types it uses.
fn main() -> Result<(), Box<dyn Error>> {
    let files: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    let plan = module_bindgen::plan(&files)?;
    write!(stdout().lock(), "{plan}")?;
    Ok(())
}
