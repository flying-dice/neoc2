use std::{
    env, fs,
    path::{Path, PathBuf},
};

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
        // Asks for a start of each function that does not depend on what else is in the program: at a multiple of 64 bytes, as
        // much as a line of the cache in many processors. Without it, any change can move a function. The same instructions of
        // `compute/string-join` then took up to 15% more time in CI, in job 46072.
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

    // What makes tables for scripts from the types of the checker.
    let lute = Path::new("../../vendor/lute/lute");
    println!("cargo::rerun-if-changed={}", lute.display());
    build
        .include(lute.join("common/include"))
        .include(lute.join("luau/include"))
        .include(lute.join("luau/src"))
        // Of Luau's own programs. Lute uses it as well.
        .include(luau.join("CLI/include"))
        .file(luau.join("CLI/src/FileUtils.cpp"));

    println!("cargo::rerun-if-changed=src");
    build
        .files([
            "src/check.cpp",
            "src/compile.cpp",
            "src/finalizers.cpp",
            "src/native_memory.cpp",
            "src/resolve.cpp",
            "src/stacks.cpp",
            "src/stdout.cpp",
            "src/syntax.cpp",
            "src/serialize.cpp",
            "src/types.cpp",
            "src/vm_memory_limit.cpp",
        ])
        .compile("luau");
}

/// A copy of the VM's headers in which `interrupt` has the type in `src/atomic_interrupt.h`.
fn headers_with_atomic_interrupt(headers: &Path) -> PathBuf {
    let own = "atomic_interrupt.h";
    let copies = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("include");
    fs::create_dir_all(&copies).unwrap();
    // These include `lua.h` from beside them, or are included from there.
    for unchanged in ["luaconf.h", "lualib.h"] {
        write_contents(&headers.join(unchanged), &copies);
    }
    let field = "void (*interrupt)(lua_State* L, int gc);";
    let lua = fs::read_to_string(headers.join("lua.h")).unwrap();
    assert_eq!(lua.matches(field).count(), 1, "`interrupt` has changed");
    let lua = lua.replace(field, "AtomicInterrupt interrupt;");
    fs::write(copies.join("lua.h"), format!("#include \"{own}\"\n{lua}")).unwrap();
    write_contents(&Path::new("src").join(own), &copies);
    copies
}

/// `fs::copy` would also copy that a file is read-only, and then the next build could not replace it.
fn write_contents(file: &Path, folder: &Path) {
    let copy = folder.join(file.file_name().unwrap());
    fs::write(copy, fs::read(file).unwrap()).unwrap();
}
