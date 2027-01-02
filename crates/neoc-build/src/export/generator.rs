//! `module-bindgen` of this repository, built for the rustc of the project, since it links that.

use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use crate::{Outcome, variable};

const MANIFEST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../module-bindgen/Cargo.toml");

/// What cargo tells build scripts, or somebody tells cargo about the project, and is wrong for another build.
const OF_THE_PROJECT: [&str; 5] = [
    "CARGO_BUILD_TARGET",
    "CARGO_BUILD_TARGET_DIR",
    "RUSTC_BOOTSTRAP",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTC_WRAPPER",
];

pub struct Generator {
    /// The driver is beside it.
    program: PathBuf,
    /// Where the crates of all plans are built, so that other projects and features need not build the same again.
    crates: PathBuf,
}

impl Generator {
    /// `folder` can be for several projects.
    pub fn build(folder: &Path) -> Outcome<Self> {
        let target_folder = &folder.join("generator");
        let mut build = without_project(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        build.args(["build", "--locked", "--bins", "--manifest-path", MANIFEST]);
        // `.cargo/config.toml` of this repository says which crates may use what is unstable. Cargo only reads it from here.
        build.current_dir(env!("CARGO_MANIFEST_DIR"));
        // They are for the crates of the project, which the plan has with them.
        build.env_remove("CARGO_ENCODED_RUSTFLAGS");
        build_into(&mut build, target_folder);
        // Nobody debugs it there, and it would take a hundred megabytes.
        build.env("CARGO_PROFILE_DEV_DEBUG", "false");
        run(build, "the generator does not compile")?;
        let name = format!("module-bindgen{}", env::consts::EXE_SUFFIX);
        Ok(Self {
            program: target_folder.join("debug").join(name),
            crates: folder.join("crates"),
        })
    }

    /// When it was built, which is later after a change to it.
    pub fn time(&self) -> Outcome<SystemTime> {
        Ok(self.program.metadata()?.modified()?)
    }

    /// Writes `bindings.rs`, `native.parts`, `native.md` and `watched` into `out`, of a crate that the package in `package` uses.
    pub fn write_parts(&self, package: &Path, out: &Path, crate_name: &str) -> Outcome {
        let mut generate = without_project(&self.program);
        generate.arg("--parts").arg(out);
        if variable("PROFILE")? == "release" {
            generate.arg("--release");
        }
        let target = variable("TARGET")?;
        if target != variable("HOST")? {
            generate.args(["--target", &target]);
        }
        generate.arg(crate_name).current_dir(package);
        build_into(&mut generate, &self.crates);
        run(
            generate,
            &format!("there are no bindings of `{crate_name}`"),
        )
    }
}

/// The settings of cargo can name both folders, and the variables count more. In those of the project, cargo would wait for the build that
/// waits for it.
fn build_into(cargo: &mut Command, folder: &Path) {
    for variable in ["CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"] {
        cargo.env(variable, folder);
    }
}

fn without_project(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    for variable in OF_THE_PROJECT {
        command.env_remove(variable);
    }
    command
}

/// Cargo shows what the program says only if the build script fails.
fn run(mut command: Command, problem: &str) -> Outcome {
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!("{problem}:\n{}", String::from_utf8_lossy(&output.stderr)).into())
}
