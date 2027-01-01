//! Has cargo build the native module of a package for this system. This is the only command that runs code of the package: cargo runs
//! its build scripts, and the library is loaded once, because only it can say what it needs of neoc.

use std::{ffi::OsString, path::Path, slice};

use native_release::{THIS, record};

use super::{
    Host,
    check::{Checked, line_for},
    say,
};
use crate::{Error, manifest::FILE as MANIFEST};

pub fn run(
    package: &Path,
    assets: Option<&Path>,
    cargo: &[OsString],
    host: &Host,
) -> Result<(), Error> {
    let checked = Checked::read(package, host)?;
    checked.tell_notes();
    let Some(native) = &checked.native else {
        say(&format!("{} has nothing to build", checked.title()));
        return Ok(());
    };
    if !native.systems.contains(THIS) {
        return Err(format!(
            "{MANIFEST}: `systems` in `native` does not name this system, {THIS}"
        ));
    }
    let assets = checked.assets(assets)?;
    let mut arguments = vec![OsString::from("--release")];
    arguments.extend_from_slice(cargo);
    let record = record(package, &checked.source(), &assets, &arguments)?;
    let others_can_need_more = native.systems.len() > 1;
    if let Some(mistake) = native.wrong_needs(slice::from_ref(&record), others_can_need_more) {
        return Err(mistake);
    }
    say(&line_for(&record));
    say(&format!("built into {}", assets.display()));
    Ok(())
}
