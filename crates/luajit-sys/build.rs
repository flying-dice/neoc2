//! Builds OpenResty's LuaJIT with its own makefile, as OpenResty does, and `shim.c` on top of it.

use std::{env, path::Path, process::Command};

fn main() {
    let source = Path::new("../../vendor/luajit2").canonicalize().unwrap();
    let out = env::var("OUT_DIR").unwrap();
    let build = Path::new(&out).join("luajit2");

    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed={}", source.join("src").display());
    // LuaJIT builds in its source folder, so it gets a copy.
    run(Command::new("cp").arg("-RT").arg(&source).arg(&build));
    run(Command::new("make")
        // Cargo's own variables would reach the makefile.
        .env_remove("TARGET")
        .env_remove("HOST")
        .current_dir(build.join("src"))
        .args(["-j4", "libluajit.a", "BUILDMODE=static", "CFLAGS=-fPIC"])
        // What OpenResty builds with.
        .arg("XCFLAGS=-DLUAJIT_NUMMODE=2 -DLUAJIT_ENABLE_LUA52COMPAT"));

    cc::Build::new()
        .file("src/shim.c")
        .include(build.join("src"))
        .opt_level(3)
        // Errors unwind through it.
        .flag("-fexceptions")
        .compile("luajit-shim");
    println!(
        "cargo::rustc-link-search=native={}",
        build.join("src").display()
    );
    println!("cargo::rustc-link-lib=static=luajit");
    println!("cargo::rustc-link-lib=m");
    println!("cargo::rustc-link-lib=dl");
}

fn run(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?}");
}
