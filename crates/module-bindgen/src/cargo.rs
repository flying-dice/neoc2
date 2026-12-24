//! Asks cargo where compiled crates are. Its folders are its own business, and have changed before.

use std::{
    env,
    error::Error,
    path::Path,
    process::{Command, Stdio},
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
    let used = used(folder, &metadata, package)?;

    let mut build = cargo(folder, "build");
    build.args(["--message-format=json-render-diagnostics", "--keep-going"]);
    build.args(["--target", SYSTEM, "--package", package]);
    // The package itself can fail, since its bindings can be what is missing. Cargo says what fails, and
    // rustc which crate is not there.
    let messages = build.output()?.stdout;
    // Cargo builds a crate a second time if a build script uses it, but not into this folder.
    let folder_of_programs = metadata["build_directory"].as_str();
    let folder_of_programs = Path::new(folder_of_programs.unwrap_or_default()).join(SYSTEM);
    Ok(arguments_for(&messages, &used, &folder_of_programs))
}

/// The crates that the package uses. The metadata has their names there, but is about the whole workspace,
/// where another package can turn on an optional crate of this one. So only what is in the tree counts.
/// The tree has no IDs. So of two crates with the same name and version, from two sources, both count if
/// one does. Nobody uses both in one package.
fn used<'a>(
    folder: &Path,
    metadata: &'a Value,
    package: &str,
) -> Result<Vec<&'a Value>, Box<dyn Error>> {
    let mut tree = cargo(folder, "tree");
    tree.args(["--package", package, "--target", SYSTEM, "--edges=normal"]);
    tree.args(["--depth=1", "--prefix=none", "--format={p} "]);
    let tree = String::from_utf8(answer(tree)?)?;
    let is_in_the_tree = |id: &Value| {
        let mut packages = list(&metadata["packages"]).filter(|package| package["id"] == *id);
        packages.any(|package| {
            let [name, version] = [&package["name"], &package["version"]]
                .map(|value| value.as_str().unwrap_or_default());
            let package = format!("{name} v{version} ");
            tree.lines().any(|line| line.starts_with(&package))
        })
    };
    let used = list(&metadata["resolve"]["nodes"])
        .filter(|node| node["id"] == package)
        .flat_map(|node| list(&node["deps"]))
        .filter(|used| list(&used["dep_kinds"]).any(|kind| kind["kind"].is_null()))
        .filter(|used| is_in_the_tree(&used["pkg"]));
    Ok(used.collect())
}

/// What cargo's messages say about the crates that it has built.
fn arguments_for(messages: &[u8], used: &[&Value], folder_of_programs: &Path) -> Vec<String> {
    let mut arguments = Vec::new();
    for line in messages.split(|&byte| byte == b'\n') {
        // What a macro prints is there too.
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let is_macro = list(&message["target"]["kind"]).any(|kind| kind == "proc-macro");
        let names: Vec<_> = used
            .iter()
            .filter(|used| used["pkg"] == message["package_id"])
            .filter_map(|used| used["name"].as_str())
            .collect();
        // Only the message about something that is built has files.
        let files = list(&message["filenames"]).filter_map(Value::as_str);
        for library in files.map(Path::new).filter(|file| is_library(file)) {
            if is_macro || library.starts_with(folder_of_programs) {
                let file = library.display();
                arguments.extend(names.iter().map(|name| format!("--extern={name}={file}")));
            }
            let folder = library.parent().unwrap_or(library);
            arguments.push(format!("-Ldependency={}", folder.display()));
        }
    }
    arguments
}

/// What cargo prints for programs.
fn answer(mut cargo: Command) -> Result<Vec<u8>, Box<dyn Error>> {
    let output = cargo.output()?;
    if !output.status.success() {
        return Err(format!("{cargo:?} ended with {}", output.status).into());
    }
    Ok(output.stdout)
}

/// The library of a macro is one that the system loads.
fn is_library(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default();
    kind == "rlib" || kind == "rmeta" || kind == env::consts::DLL_EXTENSION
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
