//! Asks cargo which rustc it takes, and where compiled crates are. Its folders are its own business, and have
//! changed before.

use std::{
    env,
    error::Error,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;

/// The system that this program runs on. Crates for another one are of no use to it.
const SYSTEM: &str = env!("SYSTEM");

/// Has cargo build the package in this folder, for this system. With the arguments, rustc finds the
/// crates that the package uses, under the names that it has for them.
pub fn rustc_arguments(folder: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let mut metadata = cargo(folder, "metadata");
    metadata.args(["--format-version=1", "--filter-platform", SYSTEM]);
    let metadata: Value = serde_json::from_slice(&answer(metadata)?)?;
    let package = metadata["resolve"]["root"].as_str();
    let package = package.ok_or("this is not the folder of a package, but of a workspace")?;

    // An unstable setting also turns on what other packages of the workspace do. The plan would obey it,
    // but the build does not.
    let alone = "unstable.feature-unification=false";
    let selection = ["--package", package, "--target", SYSTEM, "--config", alone];
    let mut plan = unstable(folder, "build");
    plan.args(selection).arg("--unit-graph");
    let plan = serde_json::from_slice(&answer(plan)?)?;
    let dependencies = dependencies(&plan)?;

    let mut build = cargo(folder, "build");
    build.args(selection);
    build.args(["--message-format=json-render-diagnostics", "--keep-going"]);
    // The package itself can fail, since its bindings can be what is missing. Cargo says what fails, and
    // rustc which crate is not there.
    let messages = run(&mut build)?.stdout;
    let folders = ["build_directory", "target_directory"];
    let folders = folders.map(|folder| metadata[folder].as_str().unwrap_or_default());
    Ok(arguments_for(&messages, &dependencies, &folders))
}

/// The crates that the package uses in cargo's plan, each with the name that the package has for it.
fn dependencies(plan: &Value) -> Result<Vec<(&str, &Value)>, Box<dyn Error>> {
    if plan["version"] != 1 {
        return Err("this version of cargo has another form of its build plan".into());
    }
    let unit = |index: &Value| plan.pointer(&format!("/units/{index}"));
    let roots: Vec<_> = list(&plan["roots"]).filter_map(unit).collect();
    // The library and the programs of a package use the same crates. Only for a library of macros, cargo
    // builds them as for a build script, so a program beside it comes first.
    let mut programs = roots.iter().filter(|root| root["platform"].is_string());
    let root = programs.next().or(roots.first());
    let root = root.ok_or("cargo builds nothing of this package")?;
    let dependencies = list(&root["dependencies"]).filter_map(|dependency| {
        let name = dependency["extern_crate_name"].as_str();
        name.zip(unit(&dependency["index"]))
    });
    Ok(dependencies.collect())
}

/// What cargo's messages say about the crates that it has built.
fn arguments_for(
    messages: &[u8],
    dependencies: &[(&str, &Value)],
    folders: &[&str],
) -> Vec<String> {
    let mut arguments = Vec::new();
    for line in messages.split(|&byte| byte == b'\n') {
        // What a macro prints is there too.
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let files = list(&message["filenames"]).filter_map(Value::as_str);
        for library in files.map(Path::new).filter(|file| is_library(file)) {
            let is_for_the_system = is_for_the_system(library, folders);
            let names = dependencies.iter().filter(|(_, dependency)| {
                dependency["pkg_id"] == message["package_id"]
                    && dependency["platform"].is_string() == is_for_the_system
            });
            let file = library.display();
            arguments.extend(names.map(|(name, _)| format!("--extern={name}={file}")));
            let folder = library.parent().unwrap_or(library);
            arguments.push(format!("-Ldependency={}", folder.display()));
        }
    }
    arguments
}

/// What macros and build scripts use has no platform in cargo's plan. Cargo builds it apart from what is for
/// the system, which has a folder of its own in that of the build and that of the results. One of these can lie
/// in the other, so the inner one counts.
fn is_for_the_system(library: &Path, folders: &[&str]) -> bool {
    let folders = folders.iter();
    let inside = folders.filter_map(|folder| library.strip_prefix(folder).ok());
    let inside = inside.min_by_key(|path| path.components().count());
    inside.is_some_and(|path| path.starts_with(SYSTEM))
}

/// The first line of what the rustc says with which cargo builds in this folder. Cargo's settings can name it.
pub fn ask_rustc(folder: &Path, question: &str) -> Result<String, Box<dyn Error>> {
    let mut rustc = unstable(folder, "rustc");
    // Cargo only starts it for a `--print`, and that answer comes after the one to our question.
    rustc.args(["--target", SYSTEM, "--print=sysroot", "--", question]);
    let answers = String::from_utf8(answer(rustc)?)?;
    Ok(answers.lines().next().unwrap_or_default().to_owned())
}

/// What cargo prints for programs.
fn answer(mut cargo: Command) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = run(&mut cargo)?;
    if !output.status.success() {
        return Err(format!("{cargo:?} ended with {}", output.status).into());
    }
    Ok(output.stdout)
}

fn run(cargo: &mut Command) -> Result<Output, String> {
    let output = cargo.output();
    output.map_err(|error| format!("{cargo:?} does not start: {error}"))
}

/// The library of a macro is one that the system loads.
fn is_library(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default();
    kind == "rlib" || kind == "rmeta" || kind == env::consts::DLL_EXTENSION
}

/// For questions that are not stable in cargo, and never for a build: with unstable things allowed, rustc has
/// more `cfg`s for a system, and cargo would keep them for later builds. The plan has them too, so it is wrong
/// about a crate that the package only uses with, or without, one of these.
fn unstable(folder: &Path, command: &str) -> Command {
    let mut cargo = cargo(folder, command);
    cargo
        .args(["--quiet", "-Zunstable-options"])
        .env("RUSTC_BOOTSTRAP", "1")
        .env("CARGO_CACHE_RUSTC_INFO", "0");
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
