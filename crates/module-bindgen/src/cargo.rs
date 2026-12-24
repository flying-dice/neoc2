//! Asks cargo where compiled crates are. Its folders are its own business, and have changed before.

use std::{
    env,
    error::Error,
    path::Path,
    process::{Command, Stdio},
};

use serde_json::Value;

/// Has cargo build the package in this folder, for this system. With the arguments, rustc finds the
/// crates that the package uses, under the names that it has for them.
pub fn rustc_arguments(folder: &Path) -> Result<Vec<String>, Box<dyn Error>> {
    let resolved = &metadata(folder)?["resolve"];
    let package = resolved["root"].as_str();
    let package = package.ok_or("this is not the folder of a package, but of a workspace")?;
    let used: Vec<_> = list(&resolved["nodes"])
        .filter(|node| node["id"] == package)
        .flat_map(|node| list(&node["deps"]))
        .filter(|used| list(&used["dep_kinds"]).any(|kind| kind["kind"].is_null()))
        .collect();

    let mut build = cargo(folder, "build");
    build.args([
        "--message-format=json-render-diagnostics",
        "--package",
        package,
    ]);
    // The package itself can fail, since its bindings can be what is missing. Cargo says what fails, and
    // rustc which crate is not there.
    let messages = build.output()?.stdout;
    let mut arguments = Vec::new();
    for message in str::from_utf8(&messages)?.lines() {
        let message: Value = serde_json::from_str(message)?;
        // Only the message about something that is built has files.
        let files = list(&message["filenames"]).filter_map(Value::as_str);
        for library in files.map(Path::new).filter(|file| is_library(file)) {
            let its_names = used
                .iter()
                .filter(|used| used["pkg"] == message["package_id"]);
            for name in its_names.filter_map(|used| used["name"].as_str()) {
                arguments.push(format!("--extern={name}={}", library.display()));
            }
            let folder = library.parent().unwrap_or(folder);
            arguments.push(format!("-Ldependency={}", folder.display()));
        }
    }
    Ok(arguments)
}

fn metadata(folder: &Path) -> Result<Value, Box<dyn Error>> {
    let mut metadata = cargo(folder, "metadata");
    metadata.args(["--format-version=1", "--filter-platform=host-tuple"]);
    let output = metadata.output()?;
    if !output.status.success() {
        return Err(format!("`cargo metadata` ended with {}", output.status).into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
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
