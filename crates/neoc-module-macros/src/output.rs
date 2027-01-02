//! Writes the types, and where the library is, into the folder that `neoc_build::setup()` names.

use std::{
    env,
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
    time::{Duration, SystemTime},
};

use proc_macro2::Span;
use syn::Error;

use crate::export;

/// What `neoc_build::setup()` sets.
const FOLDER: &str = "NEOC_MODULE_FOLDER";
const MARKER: &str = "NEOC_MODULE_MARKER";
const LIBRARY: &str = "NEOC_MODULE_LIBRARY";

/// As in `neoc_module::files`, which needs this crate.
const TYPES: &str = "native.luau";
const LOCATION: &str = "native.library";
/// What an exported crate has, and why scripts do not get the rest.
const REPORT: &str = "native.md";

/// What each marker begins with.
const MARKERS: &str = ".build-";

/// As `neoc_module::files::number_of_types`, which needs this crate. What neoc loads in the tests of `neoc-build` shows that both agree.
fn number(types: &str) -> u64 {
    let add = |number: u64, byte: u8| (number ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    types.bytes().fold(0xcbf2_9ce4_8422_2325, add)
}

/// Writes the types if this build makes a library. The number tells them from others, and the library has it too.
pub fn write(types: &str) -> syn::Result<u64> {
    let id = number(types);
    let failed = |message: String| Error::new(Span::call_site(), message);
    let settings = [FOLDER, MARKER, LIBRARY].map(|name| env::var(name).ok());
    let [Some(folder), Some(marker), Some(library)] = settings else {
        let message = "this needs a `build.rs` that calls `neoc_build::setup()`, with `neoc-build` among the `[build-dependencies]`";
        return Err(failed(message.to_owned()));
    };
    let arguments = Arguments::of_rustc().map_err(|error| failed(error.to_string()))?;
    if let Some(library) = arguments.library(&library) {
        let folder = Path::new(&folder);
        write_files(folder, &marker, types, &library).map_err(|error| {
            let message = format!(
                "cannot write the Luau types into {}: {error}",
                folder.display()
            );
            failed(message)
        })?;
    }
    Ok(id)
}

fn write_files(folder: &Path, marker: &str, types: &str, library: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    // Another build, such as with other features, sees from this that the types are no longer its own.
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if name != marker && name.as_encoded_bytes().starts_with(MARKERS.as_bytes()) {
            fs::remove_file(entry.path())?;
        }
    }
    let location = path_from(folder, library);
    let location = location
        .to_str()
        .ok_or_else(|| io::Error::other(format!("the path {} is not UTF-8", library.display())))?;
    put(&folder.join(TYPES), types)?;
    put(&folder.join(LOCATION), location)?;
    if let Some(export) = env::var_os(export::FOLDER) {
        let report = fs::read_to_string(Path::new(&export).join(REPORT))?;
        put(&folder.join(REPORT), &report)?;
    }
    put(&folder.join(marker), "")
}

/// Writes a file at once, and as an old one: cargo runs the build script again if it is newer than the last run.
fn put(path: &Path, text: &str) -> io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let new = path.with_file_name(name);
    fs::write(&new, text)?;
    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&new)?
        .set_modified(old)?;
    fs::rename(new, path)
}

/// Relative if both are in one folder somewhere, so that `target` can be seen under another path, as in a container. Then it has a `/` between
/// its parts on Windows too, as the library can be for another system, and Windows takes both.
fn path_from(folder: &Path, file: &Path) -> PathBuf {
    let shared = folder.components().zip(file.components());
    let shared = shared.take_while(|(one, other)| one == other).count();
    let is_name = |part: &Component<'_>| matches!(part, Component::Normal(_));
    if !folder.components().take(shared).any(|part| is_name(&part)) {
        return file.to_owned();
    }
    let up = folder
        .components()
        .skip(shared)
        .map(|_| Component::ParentDir);
    let parts = up.chain(file.components().skip(shared));
    let parts: Vec<_> = parts.map(Component::as_os_str).collect();
    parts.join(OsStr::new("/")).into()
}

/// What this rustc was told to do. Cargo says it nowhere else.
#[derive(Default)]
struct Arguments {
    crate_name: String,
    folder: Option<PathBuf>,
    suffix: String,
    is_library: bool,
    is_test: bool,
    links: bool,
}

impl Arguments {
    fn of_rustc() -> io::Result<Self> {
        let mut all = Vec::new();
        for argument in env::args_os().skip(1) {
            let Ok(argument) = argument.into_string() else {
                continue;
            };
            // Cargo passes a file if the command would be too long for Windows.
            match argument.strip_prefix('@') {
                Some(file) => all.extend(fs::read_to_string(file)?.lines().map(str::to_owned)),
                None => all.push(argument),
            }
        }
        Ok(Self::read(&all))
    }

    fn read(all: &[String]) -> Self {
        let mut read = Self::default();
        let mut all = all.iter();
        while let Some(argument) = all.next() {
            if argument == "--test" {
                read.is_test = true;
                continue;
            }
            let (option, value) = if let Some(value) = argument.strip_prefix("-C")
                && !value.is_empty()
            {
                ("-C", value)
            } else if let Some((option, value)) = argument.split_once('=')
                && option.starts_with("--")
            {
                (option, value)
            } else if matches!(
                &**argument,
                "--crate-name" | "--crate-type" | "--emit" | "--out-dir" | "-C" | "--codegen"
            ) {
                let value = all.next().map_or("", String::as_str);
                (argument.as_str(), value)
            } else {
                continue;
            };
            let mut parts = value.split(',');
            match option {
                "--crate-name" => value.clone_into(&mut read.crate_name),
                "--crate-type" => read.is_library |= parts.any(|kind| kind == "cdylib"),
                "--emit" => {
                    read.links |= parts.any(|what| what == "link" || what.starts_with("link="));
                }
                "--out-dir" => read.folder = Some(value.into()),
                "-C" | "--codegen" => {
                    if let Some(suffix) = value.strip_prefix("extra-filename=") {
                        suffix.clone_into(&mut read.suffix);
                    }
                }
                _ => {}
            }
        }
        read
    }

    /// Where rustc puts the library, if it makes one. `name` is how this system calls a library, with a `*` for the name of the crate.
    /// An editor and `cargo check` make none, and the types of a test can have more.
    fn library(&self, name: &str) -> Option<PathBuf> {
        let folder = self.folder.as_ref()?;
        let is_made = self.is_library && self.links && !self.is_test;
        let file = name.replace('*', &format!("{}{}", self.crate_name, self.suffix));
        is_made.then(|| folder.join(file))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(arguments: &str) -> Option<PathBuf> {
        let arguments: Vec<_> = arguments.split(' ').map(str::to_owned).collect();
        Arguments::read(&arguments).library("lib*.so")
    }

    #[test]
    fn only_a_build_of_the_library_has_one() {
        let build = "--crate-name shop src/lib.rs --crate-type cdylib --out-dir /t/deps -C extra-filename=-12";
        let expected = Some(PathBuf::from("/t/deps/libshop-12.so"));
        assert_eq!(library(&format!("{build} --emit=dep-info,link")), expected);
        assert_eq!(library(&format!("{build} --emit link")), expected);
        assert_eq!(library(&format!("{build} --emit=dep-info,metadata")), None);
        assert_eq!(library(&format!("{build} --emit=link --test")), None);
        let other = build.replace("cdylib", "rlib");
        assert_eq!(library(&format!("{other} --emit=link")), None);
        let both = format!("{other} --crate-type=cdylib --emit=link");
        assert_eq!(library(&both), expected);
        let together = "--crate-name=shop --crate-type=rlib,cdylib --out-dir=/t/deps -Cextra-filename=-12 --emit=link";
        assert_eq!(library(together), expected);
    }

    #[test]
    fn a_path_is_relative_inside_one_folder() {
        let from = |folder: &str, file: &str| path_from(Path::new(folder), Path::new(file));
        let near = from(
            "/a/target/debug/neoc/shop",
            "/a/target/debug/deps/libshop.so",
        );
        // As text, since a `Path` of Windows is the same with `\`.
        assert_eq!(near.to_str(), Some("../../deps/libshop.so"));
        let far = from("/a/target", "/b/libshop.so");
        assert_eq!(far, Path::new("/b/libshop.so"));
    }
}
