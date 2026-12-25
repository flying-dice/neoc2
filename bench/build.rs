/// Compiles the twin with the flags of `crates/luau-sys/build.rs`. Luau itself comes from there.
fn main() {
    println!("cargo::rerun-if-changed=twin.cpp");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        .opt_level(3)
        .debug(false)
        .define("NDEBUG", None)
        .define("LUA_API", "extern \"C\"")
        .define("LUACODE_API", "extern \"C\"")
        .define("LUACODEGEN_API", "extern \"C\"")
        .flag_if_supported("-fno-math-errno");
    if build.get_compiler().is_like_msvc() {
        build.flag("/EHs");
    }
    build
        .include(
            std::env::var_os("DEP_LUAU_INCLUDE")
                .expect("`luau-sys` gives this as `cargo::metadata=include`"),
        )
        .include("../vendor/luau/Compiler/include")
        .include("../vendor/luau/CodeGen/include")
        .file("twin.cpp")
        .compile("twin");
}
