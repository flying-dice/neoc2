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
        } else if part.ends_with("Analysis") {
            build.include(checker_for_many_threads(&part));
            build.include(part.join("include"));
        } else {
            build.include(part.join("include"));
        }
        let is_vm = part.ends_with("VM");
        for entry in fs::read_dir(part.join("src")).expect("run `git submodule update --init`") {
            let file = entry.unwrap().path();
            if file.ends_with("Unifiable.cpp") {
                build.file(copies_in("checker").join("Unifiable.cpp"));
            } else if is_vm && file.ends_with("lvmexecute.cpp") {
                build.file(copy_that_asks(&file, IN_PRECALL));
            } else if is_vm && file.ends_with("lvmutils.cpp") {
                build.file(copy_that_asks(&file, IN_METAMETHOD_CALLS));
            } else if file.extension().is_some_and(|extension| extension == "cpp") {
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
    let copies = copies_in("include");
    // These include `lua.h` from beside them, or are included from there.
    for unchanged in ["luaconf.h", "lualib.h"] {
        write_contents(&headers.join(unchanged), &copies);
    }
    let field = "void (*interrupt)(lua_State* L, int gc);";
    let lua = read_with(&headers.join("lua.h"), field, "AtomicInterrupt interrupt;");
    fs::write(copies.join("lua.h"), format!("#include \"{own}\"\n{lua}")).unwrap();
    write_contents(&Path::new("src").join(own), &copies);
    copies
}

/// What [`copy_that_asks`] adds. A state that is not active runs no script: there the host makes calls of its own, to clean up after a stop.
const QUESTION: &str = "    void (*interrupt)(lua_State*, int) = L->global->cb.interrupt;
    if (LUAU_UNLIKELY(!!interrupt) && L->isactive)
        interrupt(L, -1);
";

/// Where `luau_precall` starts a function, for C code of Luau or as the body of a coroutine: a C function, and a Luau function once its frame is
/// complete, so that an error names its line. Each is the lines before and after the question. A script's ordinary call has branches of its own,
/// which are indented more.
const IN_PRECALL: [(&str, &str); 2] = [
    (
        "        lua_CFunction func = ccl->c.f;\n",
        "        int n = func(L);",
    ),
    (
        "            ci->flags = LUA_CALLINFO_NATIVE;\n",
        "\n        return PCRLUA;",
    ),
];

/// Where `lvmutils.cpp` starts a metamethod itself: in `luaV_callTM` one in C, mostly of a userdata, and in `callTMluau` one in Luau.
const IN_METAMETHOD_CALLS: [(&str, &str); 2] = [
    (
        "    lua_CFunction func = clvalue(fun)->c.f;\n",
        "    int n = func(L);",
    ),
    (
        "        ci->flags |= LUA_CALLINFO_NATIVE;\n\n",
        "    luau_execute(L);",
    ),
];

/// A copy of one of the VM's files that asks `interrupt` in these places.
///
/// Luau itself asks before the calls that a script makes, and at the loops and returns of a function. So a stopped script could still start a
/// function as an error handler, as a metamethod, from `table.sort` or from `coroutine.finally`, which could change things before it first asks:
/// decisions/2026-12-25-stop-a-script-at-its-limits.md
fn copy_that_asks(original: &Path, places: [(&str, &str); 2]) -> PathBuf {
    let mut text = read(original);
    for (before, after) in places {
        let old = [before, after].concat();
        text = replaced(&text, &old, &[before, QUESTION, after].concat());
    }
    let copy = copies_in("vm").join(original.file_name().unwrap());
    fs::write(&copy, text).unwrap();
    copy
}

/// Copies of three files of the type checker, for the folder of headers that this returns to come first. In these:
/// - The numbers of types are atomic, because VMs on several threads can check at the same time, and count them together.
/// - A block of types is not lost if there is no memory for the list of blocks.
fn checker_for_many_threads(checker: &Path) -> PathBuf {
    let copies = copies_in("checker");
    let headers = copies.join("Luau");
    fs::create_dir_all(&headers).unwrap();
    let originals = checker.join("include/Luau");

    let (old, new) = (
        "static int nextIndex;",
        "static std::atomic<int> nextIndex;",
    );
    let header = read_with(&originals.join("Unifiable.h"), old, new);
    let header = header.replacen("#pragma once", "#pragma once\n#include <atomic>", 1);
    fs::write(headers.join("Unifiable.h"), header).unwrap();

    let source = checker.join("src/Unifiable.cpp");
    let source = read_with(
        &source,
        "static int nextIndex",
        "static std::atomic<int> nextIndex",
    );
    let (old, new) = (
        "int Error<Id>::nextIndex",
        "std::atomic<int> Error<Id>::nextIndex",
    );
    assert_eq!(source.matches(old).count(), 1, "`{old}` has changed");
    fs::write(copies.join("Unifiable.cpp"), source.replace(old, new)).unwrap();

    let old = "        void* block = pagedAllocate(kBlockSizeBytes);
        if (!block)
            throw std::bad_alloc();

        stuff.emplace_back(static_cast<T*>(block));";
    let new = "        stuff.push_back(nullptr);
        void* block = pagedAllocate(kBlockSizeBytes);
        if (!block)
        {
            stuff.pop_back();
            throw std::bad_alloc();
        }
        stuff.back() = static_cast<T*>(block);";
    let header = read_with(&originals.join("TypedAllocator.h"), old, new);
    fs::write(headers.join("TypedAllocator.h"), header).unwrap();
    copies
}

/// The text of the file, with `new` in the only place where it has `old`.
fn read_with(file: &Path, old: &str, new: &str) -> String {
    replaced(&read(file), old, new)
}

/// The text of the file, with the line ends of Unix.
fn read(file: &Path) -> String {
    fs::read_to_string(file).unwrap().replace("\r\n", "\n")
}

/// The text, with `new` in the only place where it has `old`.
fn replaced(text: &str, old: &str, new: &str) -> String {
    assert_eq!(text.matches(old).count(), 1, "`{old}` has changed");
    text.replace(old, new)
}

fn copies_in(folder: &str) -> PathBuf {
    let copies = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(folder);
    fs::create_dir_all(&copies).unwrap();
    copies
}

/// `fs::copy` would also copy that a file is read-only, and then the next build could not replace it.
fn write_contents(file: &Path, folder: &Path) {
    let copy = folder.join(file.file_name().unwrap());
    fs::write(copy, fs::read(file).unwrap()).unwrap();
}
