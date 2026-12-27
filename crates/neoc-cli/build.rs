use std::{
    env,
    ffi::OsStr,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

/// Where the modules behind each of Lute's aliases are. `src/files.rs` offers them all, but `@batteries` and
/// `@internal` only to the library.
const LIBRARY_FOLDERS: [(&str, &str); 4] = [
    ("@batteries", "../../vendor/lute/batteries"),
    ("@internal", "luau/internal"),
    ("@lute", "luau/lute"),
    ("@std", "../../vendor/lute/lute/std/libs"),
];

/// What the modules of `@lute` look like to Luau's type checker, by Lute itself. Ours do not say all of it.
const DEFINITIONS: &str = "../../vendor/lute/definitions";

/// As much as Linux gives. It must be at least `Vm::STACK_SIZE`, and Windows only gives a program 1 MB by itself.
const WINDOWS_STACK_SIZE: usize = 8 << 20;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        let is_msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
        let option = if is_msvc { "/STACK:" } else { "-Wl,--stack," };
        println!("cargo::rustc-link-arg={option}{WINDOWS_STACK_SIZE}");
    }
    write_list("library.rs", &LIBRARY_FOLDERS);
    write_list("definitions.rs", &[("@lute", DEFINITIONS)]);
}

/// Writes a list of modules and their sources, which `src/files.rs` includes.
fn write_list(name: &str, folders: &[(&str, &str)]) {
    let mut files = Vec::new();
    for (alias, place) in folders {
        println!("cargo::rerun-if-changed={place}");
        let folder = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join(place);
        add_files(alias, &folder, &mut files);
    }
    let definitions = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join(DEFINITIONS);
    for (name, path) in &files {
        // Lute's definitions are named `@lute/...` too, but they never run.
        let is_ours = !path.starts_with(&definitions)
            && (name.starts_with("@lute/") || name.starts_with("@internal/"));
        let source = fs::read_to_string(path).unwrap();
        assert!(
            !is_ours || source.starts_with("--!strict\n--!optimize 1\n"),
            "{name} has to start with the comments `--!strict` and `--!optimize 1`. Without the second, Luau can put a function where it is \
             called, and then `error` with a level names another line."
        );
    }
    // In the order that paths have, by their names one after the other.
    files.sort_by(|(a, _), (b, _)| Path::new(a).cmp(Path::new(b)));

    let entries = files.iter().map(|(name, path)| {
        let path = path.canonicalize().unwrap();
        format!("({name:?}, include_str!({path:?})),\n")
    });
    let list = format!("&[\n{}]", entries.collect::<String>());
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join(name);
    fs::write(out, list).unwrap();
}

fn add_files(name: &str, folder: &Path, files: &mut Vec<(String, PathBuf)>) {
    let entries = fs::read_dir(folder).unwrap_or_else(|error| {
        let folder = folder.display();
        let is_missing = error.kind() == ErrorKind::NotFound;
        let hint = if is_missing {
            ". What is in `vendor` comes with `git submodule update --init`."
        } else {
            ""
        };
        panic!("{folder}: {error}{hint}")
    });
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
