//! A native module that finds files. The search uses several threads, and scripts notice nothing of them: they call a function, and
//! get a table with the paths.

use std::sync::Mutex;

use ignore::{WalkBuilder, WalkState, overrides::OverrideBuilder};
use neoc_module::{ErrorCode, Module};

struct GlobError(ignore::Error);

impl std::fmt::Display for GlobError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl ErrorCode for GlobError {
    fn code(&self) -> &str {
        match self.0.io_error() {
            Some(_) => "io",
            None => "pattern",
        }
    }
}

/// The files in the folder, and in those inside it, whose path matches a pattern such as `**/*.luau`. In the order of their paths.
fn find(folder: &str, pattern: &str) -> Result<Vec<String>, GlobError> {
    let pattern = OverrideBuilder::new(folder)
        .add(pattern)
        .map_err(GlobError)?
        .build();
    let walk = WalkBuilder::new(folder)
        .standard_filters(false)
        .overrides(pattern.map_err(GlobError)?)
        .build_parallel();
    let found = Mutex::new(Ok(Vec::new()));
    walk.run(|| {
        Box::new(|entry| {
            let mut found = found.lock().unwrap();
            match (entry, &mut *found) {
                (Ok(entry), Ok(paths)) if entry.file_type().is_some_and(|kind| kind.is_file()) => {
                    paths.push(entry.path().to_string_lossy().into_owned());
                }
                (Ok(_), _) => {}
                (Err(error), _) => {
                    *found = Err(GlobError(error));
                    return WalkState::Quit;
                }
            }
            WalkState::Continue
        })
    });
    let mut paths = found.into_inner().unwrap()?;
    paths.sort();
    Ok(paths)
}

neoc_module::export!(|| Module::new().function_on_thread("find", find));
