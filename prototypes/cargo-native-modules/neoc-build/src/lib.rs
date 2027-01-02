//! For the `build.rs` of a native module: `neoc_build::setup()`. After it, `cargo build` is all that is needed.
use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

// The released crates would take its place.
const CHECKOUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");

pub fn setup() {
    if let Err(error) = try_setup() {
        println!("cargo::error={error}");
    }
}

fn try_setup() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let package = env::var("CARGO_PKG_NAME")?;
    // target/[TRIPLE/]PROFILE/build/.., where what follows `build` depends on the version of cargo.
    let profile = out
        .ancestors()
        .find(|folder| folder.ends_with("build"))
        .and_then(Path::parent)
        .ok_or("unknown layout of the target folder")?;
    let module = profile.join("neoc").join(&package);
    fs::create_dir_all(&module)?;
    let system = env::var("CARGO_CFG_TARGET_OS")?;
    let (prefix, suffix) = match &*system {
        "windows" => ("", "dll"),
        "macos" => ("lib", "dylib"),
        _ => ("lib", "so"),
    };
    link(
        &format!("../../{prefix}{}.{suffix}", package.replace('-', "_")),
        &module.join(format!("native.{suffix}")),
    )?;
    // The attribute `module` writes the types there.
    println!(
        "cargo::rustc-env=NEOC_TYPES={}",
        module.join("native.luau").display()
    );
    generate(&out, &module)
}

/// To where the library will be, since no build script runs after it is linked.
#[cfg(unix)]
fn link(to: &str, at: &Path) -> std::io::Result<()> {
    let _ = fs::remove_file(at);
    std::os::unix::fs::symlink(to, at)
}
#[cfg(windows)]
fn link(to: &str, at: &Path) -> std::io::Result<()> {
    let _ = fs::remove_file(at);
    std::os::windows::fs::symlink_file(to, at)
}

/// If the package exports a whole crate, has `module-bindgen` write the source for it, in a package of its own.
fn generate(out: &Path, module: &Path) -> Result<(), Box<dyn Error>> {
    let manifest: toml::Table = fs::read_to_string("Cargo.toml")?.parse()?;
    let metadata = manifest
        .get("package")
        .and_then(|package| package.get("metadata"));
    let Some(exported) =
        metadata.and_then(|metadata| metadata.get("neoc")?.get("export")?.as_str())
    else {
        return Ok(());
    };
    println!(
        "cargo::rustc-env=NEOC_EXPORT={}",
        exported.replace('-', "_")
    );
    let checkout = fs::canonicalize(CHECKOUT)?;
    let plan = out.join("plan");
    fs::create_dir_all(plan.join("src"))?;
    let mut dependencies = toml::Table::new();
    if let Some(dependency) = manifest
        .get("dependencies")
        .and_then(|all| all.get(exported))
    {
        let mut dependency = dependency.clone();
        if let Some(path) = dependency.get_mut("path") {
            *path = fs::canonicalize(path.as_str().unwrap_or_default())?
                .to_string_lossy()
                .into_owned()
                .into();
        }
        dependencies.insert(exported.to_owned(), dependency);
    }
    for (name, folder) in [
        ("luau-vm", "crates/luau-vm"),
        ("neoc-module", "crates/neoc-module"),
    ] {
        let mut dependency = toml::Table::new();
        dependency.insert(
            "path".into(),
            checkout.join(folder).to_string_lossy().into_owned().into(),
        );
        if name == "neoc-module" {
            dependency.insert("features".into(), vec!["async"].into());
        }
        dependencies.insert(name.into(), dependency.into());
    }
    let mut package: toml::Table =
        "name = \"neoc-plan\"\nversion = \"0.0.0\"\nedition = \"2024\"".parse()?;
    if let Some(metadata) = metadata {
        package.insert("metadata".into(), metadata.clone());
    }
    let mut text = toml::Table::new();
    text.insert("package".into(), package.into());
    text.insert("dependencies".into(), dependencies.into());
    text.insert("workspace".into(), toml::Table::new().into());
    fs::write(plan.join("Cargo.toml"), toml::to_string(&text)?)?;
    fs::write(plan.join("src/lib.rs"), "")?;
    if !plan.join("Cargo.lock").exists() {
        fs::copy(checkout.join("Cargo.lock"), plan.join("Cargo.lock"))?;
    }

    let generator = checkout.join("target/prototype");
    run(Command::new(env::var("CARGO")?)
        .args(["build", "-q", "-p", "module-bindgen"])
        .current_dir(&checkout)
        // Cargo holds the folder of the build around this one.
        .env("CARGO_TARGET_DIR", &generator)
        .env("CARGO_PROFILE_DEV_DEBUG", "false"))?;
    run(Command::new(generator.join("debug/module-bindgen"))
        .current_dir(&plan)
        .env("CARGO_TARGET_DIR", checkout.join("target/plan"))
        .args([
            "--native".as_ref(),
            out.as_os_str(),
            "--target".as_ref(),
            env::var("TARGET")?.as_ref(),
            exported.as_ref(),
        ]))?;
    // The source is for the root of a crate that has `neoc-module` itself. Here it is in a module of one that has `neoc-rs`.
    let source = fs::read_to_string(out.join("native.rs"))?
        .lines()
        .filter(|line| !line.starts_with("#![") && !line.starts_with("extern crate"))
        .collect::<Vec<_>>()
        .join("\n")
        .replace("::neoc_module::", "::neoc_rs::neoc_module::");
    fs::write(out.join("native.rs"), source)?;
    fs::copy(out.join("native.luau"), module.join("native.luau"))?;
    fs::copy(out.join("native.md"), module.join("native.md"))?;
    Ok(())
}

/// Without what cargo tells this build script about the package that it is for.
fn run(command: &mut Command) -> Result<(), Box<dyn Error>> {
    for name in [
        "RUSTC",
        "RUSTDOC",
        "CARGO_ENCODED_RUSTFLAGS",
        "TARGET",
        "HOST",
        "OUT_DIR",
        "RUSTC_LINKER",
        "PROFILE",
        "DEBUG",
        "OPT_LEVEL",
    ] {
        command.env_remove(name);
    }
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&output.stderr)
        .replace('\n', " | ")
        .into())
}
