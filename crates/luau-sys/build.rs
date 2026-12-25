use std::{
    env, fs,
    path::{Path, PathBuf},
};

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
        if part.ends_with("VM") {
            let headers = headers_with_atomic_interrupt(&part.join("include"));
            // For `bench/build.rs`, as `DEP_LUAU_INCLUDE`.
            println!("cargo::metadata=include={}", headers.display());
            build.include(headers);
        } else {
            build.include(part.join("include"));
        }
        for entry in fs::read_dir(part.join("src")).expect("run `git submodule update --init`") {
            let file = entry.unwrap().path();
            if file.extension().is_some_and(|extension| extension == "cpp") {
                build.file(file);
            }
        }
    }

    println!("cargo::rerun-if-changed=src");
    build
        .files([
            "src/check.cpp",
            "src/continuation.cpp",
            "src/finalizers.cpp",
            "src/stdout.cpp",
        ])
        .compile("luau");
}

/// A copy of the VM's headers in which `interrupt` has the type in `src/atomic_interrupt.h`.
fn headers_with_atomic_interrupt(headers: &Path) -> PathBuf {
    let own = "atomic_interrupt.h";
    let copies = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("include");
    fs::create_dir_all(&copies).unwrap();
    for entry in fs::read_dir(headers).unwrap() {
        let file = entry.unwrap().path();
        let mut text = fs::read_to_string(&file).unwrap();
        if file.ends_with("lua.h") {
            let field = "void (*interrupt)(lua_State* L, int gc);";
            assert_eq!(text.matches(field).count(), 1, "`interrupt` has changed");
            text = text.replace(field, "AtomicInterrupt interrupt;");
            text.insert_str(0, &format!("#include \"{own}\"\n"));
        }
        fs::write(copies.join(file.file_name().unwrap()), text).unwrap();
    }
    fs::copy(Path::new("src").join(own), copies.join(own)).unwrap();
    copies
}
