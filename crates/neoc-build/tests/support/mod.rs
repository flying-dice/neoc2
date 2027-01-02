//! Projects of authors, and scripts that use what comes out.

#![allow(dead_code, reason = "not every file with tests needs all of it")]

use std::{
    cell::RefCell,
    env,
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use luau_vm::{Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use tempfile::TempDir;

pub const WORKSPACE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The dependencies are built once for all tests. Each project has a name of its own, and so its own files there.
pub const TARGET: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/projects");

pub struct Project {
    pub folder: TempDir,
    name: &'static str,
}

impl Project {
    /// With this text in the attribute's module.
    pub fn new(name: &'static str, module: &str) -> Self {
        let folder = TempDir::new().unwrap();
        let project = Self { folder, name };
        project.write_manifest("crate-type = ['cdylib']", "");
        // Its crates are in cargo's cache already.
        let lock = Path::new(WORKSPACE).join("Cargo.lock");
        fs::copy(lock, project.path("Cargo.lock")).unwrap();
        project.write("build.rs", "fn main() {\n    neoc_build::setup();\n}\n");
        project.write_module(module);
        project
    }

    pub fn write_manifest(&self, library: &str, more: &str) {
        let name = self.name;
        let [build, module] = ["neoc-build", "neoc-module"]
            .map(|name| Path::new(WORKSPACE).join("crates").join(name));
        let manifest = format!(
            "[package]\nname = {name:?}\nversion = '0.1.0'\nedition = '2024'\n\n[workspace]\n\n[lib]\n{library}\n\n\
             [build-dependencies]\nneoc-build = {{ path = {build:?} }}\n\n\
             [dependencies]\nneoc-module = {{ path = {module:?} }}\n{more}\n"
        );
        self.write("Cargo.toml", &manifest);
    }

    /// The module begins in the third line.
    pub fn write_module(&self, module: &str) {
        let text = format!("#[neoc_module::module]\nmod own {{\n{module}\n}}\n");
        self.write("src/lib.rs", &text);
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn write(&self, name: &str, text: &str) {
        let file = self.path(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    pub fn cargo(&self, arguments: &[&str]) -> Command {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args(arguments).current_dir(self.folder.path());
        cargo.env("CARGO_TARGET_DIR", TARGET);
        cargo.env_remove("RUSTFLAGS");
        cargo
    }

    pub fn build_well(&self, arguments: &[&str]) -> String {
        succeed(self.cargo(&[&["build"], arguments].concat()))
    }

    /// What cargo says about a build that fails.
    pub fn build_badly(&self) -> String {
        let output = self.cargo(&["build"]).output().unwrap();
        let text = stderr(&output);
        assert!(!output.status.success(), "{text}");
        text
    }

    /// The module has these from its first line on, one in each.
    pub fn refuses(&self, refused: &[(&str, &str)]) {
        let output = self
            .cargo(&["check", "--message-format=short"])
            .output()
            .unwrap();
        let text = stderr(&output);
        assert!(!output.status.success(), "{text}");
        for (index, (line, expected)) in refused.iter().enumerate() {
            let place = format!("lib.rs:{}:", index + 3);
            let mut errors = text
                .lines()
                .filter(|said| said.contains(&place) && said.contains("error"));
            assert!(errors.any(|said| said.contains(expected)), "{line}: {text}");
        }
    }

    /// What the build script of the last build has written.
    pub fn out(&self, name: &str) -> PathBuf {
        let builds = Path::new(TARGET).join("debug/build").join(self.name);
        let builds = fs::read_dir(builds).unwrap().flatten();
        let files = builds.map(|build| build.path().join("out").join(name));
        let files = files.filter(|file| file.exists());
        let newest = files.max_by_key(|file| file.metadata().unwrap().modified().unwrap());
        newest.unwrap()
    }

    /// The folder of the module after `cargo build`.
    pub fn module(&self) -> PathBuf {
        self.module_in("debug")
    }

    pub fn module_in(&self, profile: &str) -> PathBuf {
        Path::new(TARGET).join(profile).join("neoc").join(self.name)
    }

    /// Where neoc finds the library.
    pub fn library(&self) -> PathBuf {
        library_of(&self.module())
    }

    pub fn types(&self) -> String {
        fs::read_to_string(self.module().join("native.luau")).unwrap()
    }

    pub fn run(&self, script: &str) {
        run(&self.module(), script).unwrap();
    }

    /// The script is right for both of Luau's type checkers.
    pub fn check(&self, script: &str) {
        let types = self.types();
        self.write("checked/own/native.luau", &types);
        let script = format!("--!strict\nlocal own = require('./own/native')\n{script}");
        self.write("checked/main.luau", &script);
        for solver in ["--solver=new", "--solver=old"] {
            let mut checker = Command::new(env!("CARGO"));
            checker.args(["run", "--quiet", "--locked", "--package=luau-analyze"]);
            checker.arg("--manifest-path");
            checker.arg(Path::new(WORKSPACE).join("Cargo.toml"));
            checker.args(["--", solver, "main.luau", "own/native.luau"]);
            let output = checker.current_dir(self.path("checked")).output().unwrap();
            let said = format!(
                "{}{}",
                stderr(&output),
                String::from_utf8_lossy(&output.stdout)
            );
            assert!(output.status.success(), "{solver}: {said}\n{types}");
        }
    }
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub fn succeed(mut command: Command) -> String {
    let output = command.output().unwrap();
    let text = stderr(&output);
    assert!(output.status.success(), "{text}");
    text
}

pub fn library_of(module: &Path) -> PathBuf {
    let location = fs::read_to_string(module.join("native.library")).unwrap();
    module.join(location)
}

/// Runs a script for which `own` is the module in this folder. Returns what it prints.
pub fn run(module: &Path, script: &str) -> Result<Vec<String>, String> {
    let name = module.file_name().unwrap().to_str().unwrap();
    let script = format!("local own = require('../{name}/native')\n{script}");
    run_beside(module, &script)
}

/// From a folder beside that of the module.
pub fn run_beside(module: &Path, script: &str) -> Result<Vec<String>, String> {
    let folder = TempDir::new_in(module.parent().unwrap()).unwrap();
    run_file(&folder.path().join("main.luau"), script)
}

/// What tells a process of this test to run a script, and where to write what came out.
pub const SCRIPT: &str = "NEOC_BUILD_TEST_SCRIPT";

/// In a process of its own, since a library stays loaded, and a later build of it would count for nothing.
pub fn run_file(file: &Path, script: &str) -> Result<Vec<String>, String> {
    fs::write(file, script).unwrap();
    let mut test = Command::new(env::current_exe().unwrap());
    test.args(["--exact", "support::runs_the_script_of_another_test"]);
    succeed({
        test.env(SCRIPT, file);
        test
    });
    let result = fs::read_to_string(file.with_extension("txt")).unwrap();
    let (is_right, said) = result.split_once('\n').unwrap();
    if is_right == "true" {
        Ok(said.lines().map(str::to_owned).collect())
    } else {
        Err(said.to_owned())
    }
}

thread_local! {
    static PRINTED: RefCell<String> = const { RefCell::new(String::new()) };
}

#[test]
fn runs_the_script_of_another_test() {
    let Some(file) = env::var_os(SCRIPT).map(PathBuf::from) else {
        return;
    };
    let script = fs::read(&file).unwrap();
    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let name = disk.name_of_script(&file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[], Everything).unwrap();
    let note = |line: &str| PRINTED.with_borrow_mut(|all| *all += &format!("{line}\n"));
    vm.offer(c"note", note).unwrap();
    let result = match vm.run(&name, &script) {
        Ok(()) => format!("true\n{}", PRINTED.take()),
        Err(error) => format!("false\n{error}"),
    };
    fs::write(file.with_extension("txt"), result).unwrap();
}
