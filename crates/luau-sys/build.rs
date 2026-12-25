use std::{fs, path::Path};

/// The parts of Luau that run scripts: the VM, the compiler, the generator of native code, `require`, and what
/// these need.
const PARTS: [&str; 8] = [
    "Common", "Ast", "Bytecode", "Compiler", "VM", "CodeGen", "Config", "Require",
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
        // The linker puts Luau's functions somewhere else whenever anything in the program changes. At any other place in
        // a line of the processor's cache, the same instructions can take 15% longer.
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

    println!("cargo::rerun-if-changed=src");
    build
        .files(["src/check.cpp", "src/continuation.cpp", "src/stdout.cpp"])
        .compile("luau");
}
