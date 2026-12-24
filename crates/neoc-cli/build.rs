use std::{
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

/// Where the modules behind each of Lute's aliases are. `src/files.rs` says who can use which.
const LIBRARY: [(&str, &str); 3] = [
    ("@batteries", "../../vendor/lute/batteries"),
    ("@lute", "luau/lute"),
    ("@std", "../../vendor/lute/lute/std/libs"),
];

const VENDORED: &str = "../../vendor/";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    // Luau's compiler needs more for deeply nested source than the 1 MB that Windows gives a program.
    // Now it has what Linux gives.
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        let is_msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
        let option = if is_msvc { "/STACK:" } else { "-Wl,--stack," };
        println!("cargo::rustc-link-arg={option}8388608");
    }
    list_library();
}

/// Writes the list of Lute's library that `src/files.rs` includes.
fn list_library() {
    let mut files = Vec::new();
    for (alias, place) in LIBRARY {
        println!("cargo::rerun-if-changed={place}");
        let folder = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join(place);
        assert!(
            folder.exists() || !place.starts_with(VENDORED),
            "{} is missing. Is the submodule there? git submodule update --init",
            folder.display()
        );
        add_files(alias, &folder, &mut files);
    }
    // In the order that paths have, by their names one after the other.
    files.sort_by(|(a, _), (b, _)| Path::new(a).cmp(Path::new(b)));

    let entries = files.iter().map(|(name, path)| {
        let path = path.canonicalize().unwrap();
        format!("({name:?}, include_str!({path:?})),\n")
    });
    let list = format!("&[\n{}]", entries.collect::<String>());
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("library.rs");
    fs::write(out, list).unwrap();
}

fn add_files(name: &str, folder: &Path, files: &mut Vec<(String, PathBuf)>) {
    let entries =
        fs::read_dir(folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display()));
    for entry in entries {
        let path = entry.unwrap().path();
        let is_folder = path.is_dir();
        if !is_folder && path.extension() != Some("luau".as_ref()) {
            continue;
        }
        let file_name = path.file_name().and_then(OsStr::to_str);
        let file_name = file_name.unwrap_or_else(|| panic!("{path:?} is not UTF-8"));
        let name = format!("{name}/{file_name}");
        if is_folder {
            add_files(&name, &path, files);
        } else {
            files.push((name, path));
        }
    }
}
