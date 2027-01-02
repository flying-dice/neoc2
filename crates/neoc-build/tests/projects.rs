//! Builds projects as a developer would, with `cargo build` alone, and runs scripts with what comes out.

use std::{
    env::consts::{DLL_EXTENSION, DLL_PREFIX, DLL_SUFFIX, EXE_SUFFIX},
    ffi::CString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use luau_vm::{Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use tempfile::TempDir;

const CRATES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

struct Project(TempDir);

impl Project {
    /// Binds a crate. `dependencies` are lines of `Cargo.toml`.
    fn new(crate_name: &str, dependencies: &str) -> Self {
        let project = Self(TempDir::new().unwrap());
        let neoc_build = format!("{CRATES}/neoc-build");
        project.write(
            "Cargo.toml",
            &format!(
                "[package]\nname = 'bound'\nversion = '0.1.0'\nedition = '2024'\n\n[lib]\ncrate-type = ['cdylib']\n\n\
                 [build-dependencies]\nneoc-build = {{ path = {neoc_build:?} }}\n\n[workspace]\n\n\
                 [dependencies]\n{dependencies}\n"
            ),
        );
        // The crates of this repository are in cargo's cache already.
        fs::copy(
            format!("{CRATES}/../Cargo.lock"),
            project.path("Cargo.lock"),
        )
        .unwrap();
        project.write(
            "build.rs",
            &format!("fn main() {{\n    neoc_build::bind({crate_name:?});\n}}\n"),
        );
        project.write(
            "src/lib.rs",
            "include!(concat!(env!(\"OUT_DIR\"), \"/bindings.rs\"));\n",
        );
        project
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.path(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn build(&self) -> Output {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.arg("build").current_dir(self.0.path());
        cargo.env("CARGO_TARGET_DIR", self.path("target"));
        cargo.output().unwrap()
    }

    fn build_well(&self) {
        let output = self.build();
        assert!(output.status.success(), "{}", stderr(&output));
    }

    /// What the last build that ran the build script has written.
    fn out(&self) -> PathBuf {
        let mut found = Vec::new();
        find(&self.path("target/debug/build"), "bindings.rs", &mut found);
        let newest = found
            .into_iter()
            .max_by_key(|file| file.metadata().unwrap().modified().unwrap());
        newest.unwrap().parent().unwrap().to_owned()
    }

    /// Runs a script beside a folder `bound` with the library and its types, as an installed package has them.
    fn run(&self, script: &str) {
        // Another one each time: a library stays loaded, and must not change then.
        let scripts = TempDir::new_in(self.0.path()).unwrap().keep();
        let folder = scripts.as_path();
        fs::create_dir_all(folder.join("bound")).unwrap();
        fs::copy(
            self.out().join("native.luau"),
            folder.join("bound/native.luau"),
        )
        .unwrap();
        let library = self.path(&format!("target/debug/{DLL_PREFIX}bound{DLL_SUFFIX}"));
        let installed = folder.join("bound/native").with_extension(DLL_EXTENSION);
        fs::copy(library, installed).unwrap();
        let script = format!("local bound = require('./bound/native')\n{script}");
        let file = folder.join("main.luau");
        fs::write(&file, &script).unwrap();

        let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
        let name = disk.name_of_script(&file).unwrap();
        let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
        let mut vm = Vm::new().unwrap();
        vm.add_require(disk, &[], Everything).unwrap();
        vm.run(&name, script.as_bytes()).unwrap();
    }

    /// The files are those that `module-bindgen --native` writes in a package that has `luau-vm` beside the same dependencies.
    fn has_what_module_bindgen_writes(&self, crate_name: &str, dependencies: &str) {
        let luau_vm = format!("{CRATES}/luau-vm");
        self.write(
            "by-hand/Cargo.toml",
            &format!(
                "[package]\nname = 'by-hand'\nversion = '0.1.0'\nedition = '2024'\n\n[workspace]\n\n\
                 [dependencies]\nluau-vm = {{ path = {luau_vm:?} }}\n{dependencies}\n"
            ),
        );
        self.write("by-hand/src/lib.rs", "");
        fs::copy(self.path("Cargo.lock"), self.path("by-hand/Cargo.lock")).unwrap();
        let ours = self.out();
        let plan = ours.join("neoc-build");
        // Without the C++ of Luau, which nothing links here.
        let settings = fs::read_to_string(plan.join(".cargo/config.toml")).unwrap();
        self.write("by-hand/.cargo/config.toml", &settings);

        let expected = self.path("expected");
        fs::create_dir_all(&expected).unwrap();
        let program = plan.join(format!("generator/debug/module-bindgen{EXE_SUFFIX}"));
        let mut generate = Command::new(program);
        generate.arg("--native").arg(&expected).arg(crate_name);
        generate.current_dir(self.path("by-hand"));
        generate.env("CARGO_TARGET_DIR", self.path("by-hand/target"));
        let output = generate.output().unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        for name in ["native.rs", "native.luau", "native.md"] {
            let [ours, expected] =
                [&ours, &expected].map(|folder| fs::read_to_string(folder.join(name)).unwrap());
            assert!(ours == expected, "{name} differs");
        }
    }
}

fn find(folder: &Path, name: &str, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap().flatten() {
        let path = entry.path();
        // What the generator and its packages are built in has none.
        if path.is_dir() && !path.ends_with("neoc-build") {
            find(&path, name, found);
        } else if path.ends_with(name) {
            found.push(path);
        }
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn neoc_module() -> String {
    let path = format!("{CRATES}/neoc-module");
    format!("neoc-module = {{ path = {path:?}, features = ['async'] }}")
}

#[test]
fn scripts_get_all_of_std() {
    let project = Project::new("std", &neoc_module());
    project.build_well();
    project.run("assert(bound.cmp.max('pear', 'plum') == 'plum')");
    project.has_what_module_bindgen_writes("std", &neoc_module());
}

#[test]
fn a_package_leaves_out_what_it_does_not_want_of_a_crate() {
    let orchard = format!("{CRATES}/orchard");
    let left_out =
        fs::read_to_string(format!("{CRATES}/orchard-picked-native/Cargo.toml")).unwrap();
    let start = left_out.find("[package.metadata").unwrap();
    let end = left_out.find("# `module-bindgen --native").unwrap();
    let dependencies = format!(
        "{}\norchard = {{ path = {orchard:?} }}\n\n{}",
        neoc_module(),
        &left_out[start..end]
    );
    let project = Project::new("orchard", &dependencies);
    project.build_well();
    project.run("assert(bound.double(4) == 8) assert(bound.greeting == nil)");
    project.has_what_module_bindgen_writes("orchard", &dependencies);
}

#[test]
fn a_change_to_a_crate_of_my_own_reaches_scripts() {
    let dependencies = format!(
        "{}\nmarket = {{ path = 'shop', package = 'my-shop', default-features = false, features = ['sale'] }}",
        neoc_module()
    );
    let project = Project::new("market", &dependencies);
    project.write(
        "shop/Cargo.toml",
        "[package]\nname = 'my-shop'\nversion = '0.1.0'\nedition = '2024'\n\n[features]\ndefault = ['full']\nfull = []\nsale = []\n",
    );
    let source = "#[cfg(feature = \"sale\")]\npub fn price() -> u32 { 3 }\n#[cfg(feature = \"full\")]\npub fn full_price() -> u32 { 4 }\n";
    project.write("shop/src/lib.rs", source);
    project.build_well();
    project.run("assert(bound.price() == 3) assert(bound.full_price == nil)");

    project.write(
        "shop/src/lib.rs",
        "pub fn weight(of: u32) -> u32 { of * 2 }\n",
    );
    project.build_well();
    project.run("assert(bound.weight(4) == 8) assert(bound.price == nil)");

    // These fail before anything is generated, so they use the project that is there.
    project.write(
        "build.rs",
        "fn main() {\n    neoc_build::bind(\"stall\");\n}\n",
    );
    let output = project.build();
    assert!(!output.status.success());
    let expected = "the project does not use a crate `stall`: run `cargo add stall`, or correct its name in build.rs";
    assert!(stderr(&output).contains(expected), "{}", stderr(&output));
}

#[test]
fn a_project_without_neoc_module_is_told_to_add_it() {
    let output = Project::new("std", "").build();
    assert!(!output.status.success());
    let expected = "the project needs `neoc-module` in its `dependencies`";
    assert!(stderr(&output).contains(expected), "{}", stderr(&output));
}
