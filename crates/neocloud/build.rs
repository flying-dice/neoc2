//! Puts the modules of Lute's `@std` that apps get into the program, if the build says where they are: BUNDLE.md
//! Also checks that the files of the console are there, which `src/console.rs` puts into the program.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

const VARIABLE: &str = "NEOCLOUD_LUAU_BUNDLE";
/// What `console/scripts/pack.mjs` writes. It is checked in, so that this build needs neither Node nor Bun.
const CONSOLE: &str = "console.tar.gz";

/// All that is read of the folder. The other modules of `@std` need one that apps do not get, and `src/library.rs` has their names.
const FILES: [&str; 17] = [
    "json.luau",
    "net.luau",
    "path/pathinterface.luau",
    "path/posix/types.luau",
    "path/types.luau",
    "path/win32/types.luau",
    "stringext.luau",
    "tableext.luau",
    "task.luau",
    "test/assert.luau",
    "test/env.luau",
    "test/failure.luau",
    "test/init.luau",
    "test/reporter.luau",
    "test/types.luau",
    "time/duration.luau",
    "time/init.luau",
];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={CONSOLE}");
    println!("cargo::rerun-if-env-changed={VARIABLE}");
    println!("cargo::rustc-check-cfg=cfg(neocloud_bundle)");

    assert!(
        Path::new(CONSOLE).is_file(),
        "crates/neocloud/{CONSOLE} is missing. Get it from Git, or make it in crates/neocloud/console: \
         bun install --frozen-lockfile && bun run build && node scripts/pack.mjs"
    );

    let files = match env::var_os(VARIABLE) {
        Some(folder) => {
            println!("cargo::rustc-cfg=neocloud_bundle");
            read_bundle(Path::new(&folder))
        }
        None => Vec::new(),
    };
    // As Rust writes strings for `{:?}`, they are literals with the same content.
    let list = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("bundled.rs");
    fs::write(list, format!("&{files:?}")).unwrap();
}

/// The path of each file as the library has it, and its source. Anything that is wrong with the folder ends the build, so that no program
/// lacks a part of what it was to have.
fn read_bundle(folder: &Path) -> Vec<(String, String)> {
    // Cargo runs this in the folder of the crate, so a relative path would not mean what it does for who set it.
    assert!(
        folder.is_absolute(),
        "{VARIABLE} must be an absolute path, and is {folder:?}"
    );
    let mut files = Vec::new();
    let mut problems = Vec::new();
    for name in FILES {
        let file = folder.join(name);
        println!("cargo::rerun-if-changed={}", file.display());
        match fs::read_to_string(&file) {
            Ok(source) if source.trim().is_empty() => problems.push(format!("{name}: is empty")),
            Ok(source) => files.push((format!("@std/{name}"), source)),
            Err(error) => problems.push(format!("{name}: {error}")),
        }
    }
    assert!(
        problems.is_empty(),
        "{VARIABLE} is {folder:?}, which is not the folder `lute/std/libs` of Lute:\n{}",
        problems.join("\n")
    );
    files
}
