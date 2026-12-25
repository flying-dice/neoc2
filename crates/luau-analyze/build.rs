use std::{
    fs,
    path::{Path, PathBuf},
};

/// The parts of Luau that `luau-analyze` consists of, as in Luau's `CMakeLists.txt`.
const PARTS: [&str; 8] = [
    "Common", "Ast", "Bytecode", "Compiler", "VM", "Config", "Require", "Analysis",
];
/// Of the command line tools, only these files are for `luau-analyze`.
const PROGRAM: [&str; 5] = [
    "Analyze.cpp",
    "AnalyzeRequirer.cpp",
    "FileUtils.cpp",
    "Flags.cpp",
    "VfsNavigator.cpp",
];

fn main() -> Result<(), String> {
    let luau = Path::new("../../vendor/luau");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        // It checks small scripts, so what counts is how long it takes to build.
        .opt_level(1)
        .debug(false)
        .define("NDEBUG", None)
        .include(luau.join("CLI/include"));
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHsc");
    }

    for part in PARTS {
        let part = luau.join(part);
        println!("cargo::rerun-if-changed={}", part.display());
        build.include(part.join("include"));
        for file in files_in(&part.join("src"))? {
            if file.extension().is_some_and(|extension| extension == "cpp") {
                build.file(file);
            }
        }
    }

    let tools = luau.join("CLI");
    println!("cargo::rerun-if-changed={}", tools.display());
    println!("cargo::rerun-if-changed=build.rs");
    build
        .files(PROGRAM.map(|file| tools.join("src").join(file)))
        .compile("luau-analyze");
    Ok(())
}

fn files_in(folder: &Path) -> Result<Vec<PathBuf>, String> {
    fs::read_dir(folder)
        .and_then(|entries| entries.map(|entry| Ok(entry?.path())).collect())
        .map_err(|error| {
            let folder = folder.display();
            format!(
                "cannot read {folder}: {error}. Without Luau, run `git submodule update --init`"
            )
        })
}
