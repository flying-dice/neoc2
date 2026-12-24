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

/// A crate that the package uses, in cargo's plan.
struct Dependency<'a> {
    /// The name that the package has for it.
    name: &'a str,
    package: &'a Value,
    /// What macros and build scripts use, cargo builds once more, and not for the target.
    is_for_target: bool,
}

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
    let plan = plan(folder, &selection)?;
    let dependencies = dependencies(&plan)?;

    // Settings can name a second folder, for the results, and one can lie in the other. With only one, we can
    // tell what is built for the system.
    let build_folder = metadata["build_directory"].as_str().unwrap_or_default();
    let mut build = cargo(folder, "build");
    build.args(selection).args(["--target-dir", build_folder]);
    build.args(["--message-format=json-render-diagnostics", "--keep-going"]);
    // The package itself can fail, since its bindings can be what is missing. Cargo says what fails, and
    // rustc which crate is not there.
    let messages = run(&mut build)?.stdout;
    Ok(arguments_for(&messages, &dependencies, build_folder))
}

/// What cargo would build.
fn plan(folder: &Path, selection: &[&str]) -> Result<Value, Box<dyn Error>> {
    let mut plan = unstable(folder, "build");
    plan.args(selection).arg("--unit-graph");
    let plan: Value = serde_json::from_slice(&answer(plan)?)?;
    if plan["version"] != 1 {
        return Err("this version of cargo has another form of its build plan".into());
    }
    Ok(plan)
}

fn dependencies(plan: &Value) -> Result<Vec<Dependency<'_>>, Box<dyn Error>> {
    let unit = |index: &Value| plan.pointer(&format!("/units/{index}"));
    let roots: Vec<_> = list(&plan["roots"]).filter_map(unit).collect();
    let is_for_target = |unit: &Value| unit["platform"].is_string();
    // The library and the programs of a package use the same crates. Only for a library of macros, cargo
    // builds them as for a build script, so a program beside it comes first.
    let for_target = roots.iter().find(|root| is_for_target(root));
    let root = for_target.or(roots.first());
    let root = root.ok_or("cargo builds nothing of this package")?;
    let dependencies = list(&root["dependencies"])
        .filter_map(|dependency| {
            let unit = unit(&dependency["index"])?;
            Some(Dependency {
                name: dependency["extern_crate_name"].as_str()?,
                package: &unit["pkg_id"],
                is_for_target: is_for_target(unit),
            })
        })
        // Its own build script is there too, under the ID that its library has.
        .filter(|dependency| *dependency.package != root["pkg_id"]);
    Ok(dependencies.collect())
}

/// What cargo's messages say about the crates that it has built.
fn arguments_for(messages: &[u8], dependencies: &[Dependency], build_folder: &str) -> Vec<String> {
    let mut arguments = Vec::new();
    for line in messages.split(|&byte| byte == b'\n') {
        // What a macro prints is there too, which can even be the messages of another cargo.
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let files = list(&message["filenames"]).filter_map(Value::as_str);
        for library in files.map(Path::new).filter(|file| is_library(file)) {
            let Ok(inside) = library.strip_prefix(build_folder) else {
                continue;
            };
            let is_for_target = inside.starts_with(SYSTEM);
            let file = library.display();
            for dependency in dependencies {
                if *dependency.package == message["package_id"]
                    && dependency.is_for_target == is_for_target
                {
                    arguments.push(format!("--extern={}={file}", dependency.name));
                }
            }
            let folder = library.parent().unwrap_or(library);
            arguments.push(format!("-Ldependency={}", folder.display()));
        }
    }
    arguments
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

/// Whether rustc takes the file for a crate. One of macros is a library that the system loads.
fn is_library(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default();
    kind == "rlib" || kind == "rmeta" || kind == env::consts::DLL_EXTENSION
}

/// For questions that are not stable in cargo, and never for a build. Only cargo may use what is unstable for
/// them, and the rustc that it asks may not, as in the build. Else rustc has more `cfg`s for a system, with
/// which the plan can have other crates than the build.
fn unstable(folder: &Path, command: &str) -> Command {
    let as_in_the_build = env::var("RUSTC_BOOTSTRAP").unwrap_or("0".to_owned());
    let as_in_the_build = format!("env.RUSTC_BOOTSTRAP.value={as_in_the_build:?}");
    let mut cargo = cargo(folder, command);
    cargo
        .args(["--quiet", "-Zunstable-options"])
        .args(["--config", &as_in_the_build])
        .args(["--config", "env.RUSTC_BOOTSTRAP.force=true"])
        .env("RUSTC_BOOTSTRAP", "1");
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
