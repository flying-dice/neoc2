//! Asks cargo which rustc it takes, and where compiled crates are. Its folders have changed before, so we only
//! rely on one thing: in the folder of a build, what is for a named target lies in a folder of that name.

use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;

/// The system that this program runs on.
pub const SYSTEM: &str = env!("SYSTEM");

/// Stands between the arguments for rustc of two systems, where the driver gets those of several. rustc has no such option.
pub const NEXT_SYSTEM: &str = "--next-system";

/// A crate that the package uses, in cargo's plan.
struct Dependency<'a> {
    /// The name that the package has for it.
    name: &'a str,
    package_id: &'a str,
    /// Not if macros or build scripts use it. For them, cargo builds a crate on its own.
    is_for_target: bool,
}

/// A crate that cargo has built.
struct Library<'a> {
    file: &'a Path,
    package_id: &'a str,
    is_for_target: bool,
}

/// What a build of a package leaves.
pub struct Built {
    /// With these, rustc finds the crates that the package uses, under the names that it has for them.
    pub rustc_arguments: Vec<String>,
    /// What the build scripts of crates have asked cargo to watch: for each, the package id, a tab and the words for cargo, such as
    /// `rerun-if-env-changed=CC`.
    pub watched: Vec<String>,
}

/// Has cargo build the package in this folder, for the system `target`, with `release` as for a release.
///
/// There is an answer also if the build fails. Then rustc says which crate is missing, if a plan needs it.
pub fn build(folder: &Path, target: &str, release: bool) -> Result<Built, Box<dyn Error>> {
    let metadata = metadata(folder)?;
    let package = package(folder, &metadata)?["id"].as_str();
    let package = package.ok_or("cargo gives the package no id")?;

    // An unstable setting also turns on what other packages of the workspace do. The plan would obey it,
    // but the build does not.
    let no_unification = "unstable.feature-unification=false";
    let mut selection = vec![
        "--package",
        package,
        "--target",
        target,
        "--config",
        no_unification,
    ];
    selection.extend(release.then_some("--release"));
    // For another system, this computer may lack the C++ compiler that Luau needs. Nothing is linked to plan, so cargo can do
    // without what the build script of `luau-sys` would make.
    let without_luau = format!("target.{target}.luau.rustc-link-lib=[]");
    if target != SYSTEM {
        selection.extend(["--config", &without_luau]);
    }

    // Settings can name a second folder, for the results, and one can lie in the other. With only one, we can
    // tell what is built for the system.
    let build_folder = metadata["build_directory"].as_str().unwrap_or_default();
    let mut build = cargo(folder, "build");
    build.args(&selection).args(["--target-dir", build_folder]);
    build.args(["--message-format=json-render-diagnostics", "--keep-going"]);
    // The package itself can fail, since its bindings can be what is missing. Cargo says what fails, and
    // rustc which crate is not there.
    let messages = output_of(&mut build)?.stdout;

    // After the build, so that the versions in `Cargo.lock` are never the choice of an unstable setting.
    let plan = plan(folder, &selection)?;
    let dependencies = dependencies(&plan)?;
    let mut arguments = arguments_for(&messages, &dependencies, build_folder, target);
    if target != SYSTEM {
        arguments.push(format!("--target={target}"));
    }
    Ok(Built {
        rustc_arguments: arguments,
        watched: watched(&messages)?,
    })
}

/// Cargo's messages do not have this, so it comes from the file in which cargo keeps what a build script printed. That is part of its own
/// folders, for the one version of Rust that this is for.
fn watched(messages: &[u8]) -> Result<Vec<String>, Box<dyn Error>> {
    let mut watched = BTreeSet::new();
    for script in messages_about(messages, "build-script-executed") {
        let (Some(package), Some(out)) =
            (script["package_id"].as_str(), script["out_dir"].as_str())
        else {
            continue;
        };
        let file = Path::new(out).with_file_name("run").join("stdout");
        let printed = fs::read(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        for line in String::from_utf8_lossy(&printed).lines() {
            let said = line.strip_prefix("cargo::").or(line.strip_prefix("cargo:"));
            if let Some(said) = said.filter(|said| said.starts_with("rerun-if-")) {
                watched.insert(format!("{package}\t{said}"));
            }
        }
    }
    Ok(watched.into_iter().collect())
}

/// Whether the rustc that cargo takes in this folder has a std for the system.
pub fn check_std(folder: &Path, target: &str) -> Result<(), Box<dyn Error>> {
    let libraries = ask_rustc_of(folder, target, "--print=target-libdir")?;
    let is_std = |name: &str| name.starts_with("libstd-") && name.ends_with(".rlib");
    let has_std = fs::read_dir(libraries).is_ok_and(|files| {
        files
            .flatten()
            .any(|file| file.file_name().to_str().is_some_and(is_std))
    });
    if has_std {
        return Ok(());
    }
    Err(format!("there is no std for `{target}` here: run `rustup target add {target}`").into())
}

/// What `package.metadata.module-bindgen` of the package in this folder says, or `null`.
pub fn left_out(folder: &Path) -> Result<Value, Box<dyn Error>> {
    let metadata = metadata(folder)?;
    Ok(package(folder, &metadata)?["metadata"]["module-bindgen"].clone())
}

/// Without the dependencies, because other packages of the workspace can have some that are not here.
fn metadata(folder: &Path) -> Result<Value, Box<dyn Error>> {
    let mut metadata = cargo(folder, "metadata");
    metadata.args(["--format-version=1", "--no-deps"]);
    Ok(serde_json::from_slice(&checked_stdout(metadata)?)?)
}

/// Of the package in this folder, which can be one of many in the metadata.
fn package<'a>(folder: &Path, metadata: &'a Value) -> Result<&'a Value, Box<dyn Error>> {
    let mut manifest = cargo(folder, "locate-project");
    manifest.arg("--message-format=plain");
    let manifest = String::from_utf8(checked_stdout(manifest)?)?;
    let mut packages = list(&metadata["packages"]);
    let package = packages.find(|package| package["manifest_path"] == manifest.trim_end());
    package.ok_or("this is not the folder of a package, but of a workspace".into())
}

/// What cargo would build.
fn plan(folder: &Path, selection: &[&str]) -> Result<Value, Box<dyn Error>> {
    let mut plan = unstable(folder, "build");
    plan.args(selection).arg("--unit-graph");
    let plan: Value = serde_json::from_slice(&checked_stdout(plan)?)?;
    if plan["version"] != 1 {
        return Err("this version of cargo has another form of its build plan".into());
    }
    Ok(plan)
}

fn dependencies(plan: &Value) -> Result<Vec<Dependency<'_>>, Box<dyn Error>> {
    let unit_at = |index: &Value| plan["units"].get(index.as_u64()? as usize);
    let roots: Vec<_> = list(&plan["roots"]).filter_map(unit_at).collect();
    let is_for_target = |unit: &Value| unit["platform"].is_string();
    // The library and the programs of a package use the same crates. Only for a library of macros, cargo
    // builds them as for a build script, so a program beside it comes first.
    let for_target = roots.iter().find(|root| is_for_target(root));
    let root = for_target.or(roots.first());
    let root = root.ok_or("cargo builds nothing of this package")?;
    let dependencies: Vec<_> = list(&root["dependencies"])
        .filter_map(|dependency| {
            let unit = unit_at(&dependency["index"])?;
            Some(Dependency {
                name: dependency["extern_crate_name"].as_str()?,
                package_id: unit["pkg_id"].as_str()?,
                is_for_target: is_for_target(unit),
            })
        })
        // What is its own is there too, such as its build script, and the library beside a program.
        .filter(|dependency| root["pkg_id"] != dependency.package_id)
        .collect();
    if dependencies
        .iter()
        .any(|dependency| dependency.name == "std")
    {
        return Err(
            "this package calls another crate `std`, but bindings need the one of Rust".into(),
        );
    }
    Ok(dependencies)
}

/// Where rustc finds the crates that cargo has built.
fn arguments_for(
    messages: &[u8],
    dependencies: &[Dependency],
    build_folder: &str,
    target: &str,
) -> Vec<String> {
    let artifacts: Vec<_> = artifacts(messages).collect();
    let libraries: Vec<_> = libraries(&artifacts, build_folder, target).collect();
    // Without any file, rustc takes its own `core` if the package has this name for a crate that does not
    // compile. With one that is not there, it says so.
    let not_built = Path::new(build_folder).join("not-built");
    let mut arguments = Vec::new();
    for dependency in dependencies {
        let built = libraries.iter().filter(|library| {
            library.package_id == dependency.package_id
                && library.is_for_target == dependency.is_for_target
        });
        let mut files: Vec<_> = built.map(|library| library.file).collect();
        if files.is_empty() {
            files.push(&not_built);
        }
        for file in files {
            arguments.push(format!("--extern={}={}", dependency.name, file.display()));
        }
    }
    let folders: BTreeSet<_> = libraries
        .iter()
        .filter_map(|library| library.file.parent())
        .collect();
    for folder in folders {
        arguments.push(format!("-Ldependency={}", folder.display()));
    }
    arguments
}

/// The files that rustc takes for crates.
fn libraries<'a>(
    artifacts: &'a [Value],
    build_folder: &'a str,
    target: &'a str,
) -> impl Iterator<Item = Library<'a>> {
    artifacts.iter().flat_map(move |artifact| {
        let files = list(&artifact["filenames"])
            .filter_map(Value::as_str)
            .map(Path::new);
        files
            .filter(|file| is_library(file))
            .filter_map(move |file| {
                let inside = file.strip_prefix(build_folder).ok()?;
                Some(Library {
                    file,
                    package_id: artifact["package_id"].as_str()?,
                    is_for_target: inside.starts_with(target),
                })
            })
    })
}

/// The first line of the answer that rustc gives. It is the rustc that cargo takes in this folder, which cargo's
/// settings can name.
pub fn ask_rustc(folder: &Path, question: &str) -> Result<String, Box<dyn Error>> {
    ask_rustc_of(folder, SYSTEM, question)
}

/// As [`ask_rustc`], about a system.
fn ask_rustc_of(folder: &Path, target: &str, question: &str) -> Result<String, Box<dyn Error>> {
    let mut rustc = unstable(folder, "rustc");
    // Cargo only starts it for a `--print`, and that answer comes after the one to our question.
    rustc.args(["--target", target, "--print=sysroot", "--", question]);
    let answers = String::from_utf8(checked_stdout(rustc)?)?;
    Ok(answers.lines().next().unwrap_or_default().to_owned())
}

/// The messages about what cargo has built. What a macro prints is there too, and cargo does not mark it. So one
/// that prints such messages about files in the build folder can deceive us.
fn artifacts(messages: &[u8]) -> impl Iterator<Item = Value> {
    messages_about(messages, "compiler-artifact")
}

fn messages_about<'a>(messages: &'a [u8], reason: &'a str) -> impl Iterator<Item = Value> + 'a {
    let lines = messages.split(|&byte| byte == b'\n');
    let messages = lines.filter_map(|line| serde_json::from_slice::<Value>(line).ok());
    messages.filter(move |message| message["reason"] == reason)
}

/// What cargo prints for programs, if it succeeds.
fn checked_stdout(mut cargo: Command) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = output_of(&mut cargo)?;
    if !output.status.success() {
        return Err(format!("{cargo:?} ended with {}", output.status).into());
    }
    Ok(output.stdout)
}

fn output_of(cargo: &mut Command) -> Result<Output, String> {
    let output = cargo.output();
    output.map_err(|error| format!("{cargo:?} does not start: {error}"))
}

/// Whether rustc takes the file for a crate. One of macros is a library that the system loads.
fn is_library(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default();
    kind == "rlib" || kind == "rmeta" || kind == env::consts::DLL_EXTENSION
}

/// For questions that are not stable in cargo, and never for a build. The variable is cargo's own, and makes
/// only cargo a nightly one, as rust-analyzer does. `RUSTC_BOOTSTRAP` would reach rustc too, which then has more
/// `cfg`s for a system, and the plan could have other crates than the build.
fn unstable(folder: &Path, command: &str) -> Command {
    let mut cargo = cargo(folder, command);
    cargo
        .args(["--quiet", "-Zunstable-options"])
        .env("__CARGO_TEST_CHANNEL_OVERRIDE_DO_NOT_USE_THIS", "nightly");
    cargo
}

/// What cargo says to people, it prints itself.
fn cargo(folder: &Path, command: &str) -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or("cargo".into()));
    cargo
        .arg(command)
        .current_dir(folder)
        .stderr(Stdio::inherit());
    cargo
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}
