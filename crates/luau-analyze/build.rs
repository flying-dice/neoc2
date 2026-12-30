use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// The parts of Luau that `luau-analyze` consists of, as in Luau's `CMakeLists.txt`.
const PARTS: [&str; 8] = [
    "Common", "Ast", "Bytecode", "Compiler", "VM", "Config", "Require", "Analysis",
];
/// Of the command line tools, only these files and `Analyze.cpp` are for `luau-analyze`.
const PROGRAM: [&str; 4] = [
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
        // Its linker does not look for `main` in a library by itself. The stack is as in Luau's `CMakeLists.txt`.
        println!("cargo::rustc-link-arg-bins=/SUBSYSTEM:CONSOLE");
        println!("cargo::rustc-link-arg-bins=/STACK:2097152");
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
    // What a bare name is, as for `require` in `luau-sys`.
    let shared = Path::new("../luau-sys/src");
    println!(
        "cargo::rerun-if-changed={}",
        shared.join("bare_name.h").display()
    );
    build
        .include(shared)
        .file(analyze_with_bare_packages(&tools.join("src/Analyze.cpp"))?)
        .files(PROGRAM.map(|file| tools.join("src").join(file)))
        .compile("luau-analyze");
    Ok(())
}

/// A copy of Luau's `Analyze.cpp`, which has the `main` of `luau-analyze`, with the option `--bare-packages`: a bare name such as
/// `pears` is then `@pears`.
fn analyze_with_bare_packages(original: &Path) -> Result<PathBuf, String> {
    let changes = [
        (
            "#include \"Luau/RequireNavigator.h\"\n",
            "#include \"Luau/RequireNavigator.h\"
#include \"bare_name.h\"

static bool hasBarePackages = false;
",
        ),
        (
            "        else if (strcmp(argv[i], \"--solver=old\") == 0)\n",
            "        else if (strcmp(argv[i], \"--bare-packages\") == 0)
            hasBarePackages = true;
        else if (strcmp(argv[i], \"--solver=old\") == 0)
",
        ),
        (
            "            std::string path{expr->value.data, expr->value.size};\n",
            "            std::string path{expr->value.data, expr->value.size};
            if (hasBarePackages && isBareName(path))
                path.insert(0, \"@\");
",
        ),
    ];
    let mut text = fs::read_to_string(original)
        .map_err(|error| format!("cannot read {}: {error}", original.display()))?
        .replace("\r\n", "\n");
    for (old, new) in changes {
        if text.matches(old).count() != 1 {
            return Err(format!("`{old}` in {} has changed", original.display()));
        }
        text = text.replace(old, new);
    }
    let out = env::var_os("OUT_DIR").ok_or("cargo has set no OUT_DIR")?;
    let copy = PathBuf::from(out).join("Analyze.cpp");
    fs::write(&copy, text).map_err(|error| format!("cannot write {}: {error}", copy.display()))?;
    Ok(copy)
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
