use std::{
    env, fs,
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
    if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!("cargo::rustc-link-arg=/STACK:8388608"); // What Linux gives.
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
    files.sort();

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
        let name = format!("{name}/{}", path.file_name().unwrap().to_str().unwrap());
        if path.is_dir() {
            add_files(&name, &path, files);
        } else if name.ends_with(".luau") {
            files.push((name, path));
        }
    }
}
