//! A native module that finds files. The search uses several threads, and scripts notice nothing of them: they call a function, and
//! get a table with the paths.

use std::{
    fmt::{self, Display, Formatter},
    fs, io,
    path::PathBuf,
    sync::Mutex,
};

use globset::GlobBuilder;
use ignore::{WalkBuilder, WalkState};
use neoc_module::{ErrorCode, Module};

enum GlobError {
    Pattern(globset::Error),
    Folder(io::Error),
    Search(ignore::Error),
}

impl Display for GlobError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pattern(error) => error.fmt(formatter),
            Self::Folder(error) => error.fmt(formatter),
            Self::Search(error) => error.fmt(formatter),
        }
    }
}

impl ErrorCode for GlobError {
    fn code(&self) -> &str {
        match self {
            Self::Pattern(_) => "pattern",
            Self::Folder(_) | Self::Search(_) => "io",
        }
    }
}

/// The bytes, because not every name is UTF-8. With `/` on every system.
fn bytes_of(path: PathBuf) -> Vec<u8> {
    let mut bytes = path.into_os_string().into_encoded_bytes();
    if cfg!(windows) {
        for byte in bytes.iter_mut().filter(|byte| **byte == b'\\') {
            *byte = b'/';
        }
    }
    bytes
}

/// The files in the folder, and in those inside it, whose path from there matches a pattern such as `**/*.luau`. In the order of their paths.
fn find(folder: &str, pattern: &str) -> Result<Vec<Vec<u8>>, GlobError> {
    let pattern = GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(GlobError::Pattern)?
        .compile_matcher();
    // The search would take a file for a folder with only itself in it.
    fs::read_dir(folder).map_err(GlobError::Folder)?;
    let walk = WalkBuilder::new(folder)
        .standard_filters(false)
        .build_parallel();
    let found = Mutex::new(Ok(Vec::new()));
    walk.run(|| {
        Box::new(|entry| {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    *found.lock().unwrap() = Err(GlobError::Search(error));
                    return WalkState::Quit;
                }
            };
            let is_file = entry.file_type().is_some_and(|kind| kind.is_file());
            let path = entry.path().strip_prefix(folder);
            if is_file && path.is_ok_and(|path| pattern.is_match(path)) {
                // After an error, nobody asks for them.
                if let Ok(paths) = &mut *found.lock().unwrap() {
                    paths.push(entry.into_path());
                }
            }
            WalkState::Continue
        })
    });
    let mut paths = found.into_inner().unwrap()?;
    paths.sort();
    Ok(paths.into_iter().map(bytes_of).collect())
}

neoc_module::export!(|| Module::new().function_on_thread("find", find));
