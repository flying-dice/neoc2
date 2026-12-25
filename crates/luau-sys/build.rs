use std::{fs, path::Path};

/// The parts of Luau that run scripts: the VM, the compiler, the generator of native code, `require`, and what
/// these need. And the type checker, `Analysis`.
const PARTS: [&str; 9] = [
    "Common", "Ast", "Bytecode", "Compiler", "VM", "CodeGen", "Config", "Require", "Analysis",
];

fn main() {
    let luau = Path::new("../../vendor/luau");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        // The same in every profile: a slow Luau, or one with assertions, is of no use here.
        .opt_level(3)
        .debug(false)
        .define("NDEBUG", None)
        .define("LUA_API", "extern \"C\"")
        .define("LUACODE_API", "extern \"C\"")
        .define("LUACODEGEN_API", "extern \"C\"")
        // CodeGen works on the inside of the VM.
        .include(luau.join("VM/src"))
        // As upstream does.
        .flag_if_supported("-fno-math-errno")
        // Every function starts at a line of the processor's cache, which has 64 bytes. Otherwise the start depends on what else
        // is in the program, so any change can move it. The same instructions of `compute/string-join` took up to 15% more time
        // in CI, in job 46072.
        .flag_if_supported("-falign-functions=64");
    if build.get_compiler().is_like_msvc() {
        // Errors are C++ exceptions, and may pass through `extern "C"` functions.
        build.flag("/EHs");
    }

    for part in PARTS {
        let part = luau.join(part);
        println!("cargo::rerun-if-changed={}", part.display());
        build.include(part.join("include"));
        for entry in fs::read_dir(part.join("src")).expect("run `git submodule update --init`") {
            let file = entry.unwrap().path();
            if file.extension().is_some_and(|extension| extension == "cpp") {
                build.file(file);
            }
        }
    }

    // What makes tables for scripts from the types of the checker.
    let lute = Path::new("../../vendor/lute/lute");
    println!("cargo::rerun-if-changed={}", lute.display());
    build
        .include(lute.join("common/include"))
        .include(lute.join("luau/include"))
        .file(lute.join("luau/src/type.cpp"));

    println!("cargo::rerun-if-changed=src");
    build
        .files([
            "src/check.cpp",
            "src/compile.cpp",
            "src/native_memory.cpp",
            "src/stdout.cpp",
            "src/syntax.cpp",
            "src/types.cpp",
            "src/vm_memory_limit.cpp",
        ])
        .compile("luau");
}
