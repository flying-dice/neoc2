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

struct Project {
    folder: TempDir,
    rustflags: &'static str,
    /// Of `target`, where cargo puts the library.
    subfolder: &'static str,
}

impl Project {
    /// Binds a crate. `dependencies` are lines of `Cargo.toml`.
    fn new(crate_name: &str, dependencies: &str) -> Self {
        let project = Self {
            folder: TempDir::new().unwrap(),
            rustflags: "",
            subfolder: "debug",
        };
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
        self.folder.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.path(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn build(&self, arguments: &[&str]) -> Output {
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .arg("build")
            .args(arguments)
            .current_dir(self.folder.path());
        cargo.env("CARGO_TARGET_DIR", self.path("target"));
        cargo.env("RUSTFLAGS", self.rustflags);
        cargo.output().unwrap()
    }

    fn build_well(&self, arguments: &[&str]) {
        let output = self.build(arguments);
        assert!(output.status.success(), "{}", stderr(&output));
    }

    /// What the last build that ran the build script has written.
    fn out(&self) -> PathBuf {
        let mut found = Vec::new();
        find(self.folder.path(), "bindings.rs", &mut found);
        let newest = found
            .into_iter()
            .max_by_key(|file| file.metadata().unwrap().modified().unwrap());
        newest.unwrap().parent().unwrap().to_owned()
    }

    /// Runs a script beside a folder `bound` with the library and its types, as an installed package has them.
    fn run(&self, script: &str) {
        // Another one each time: a library stays loaded, and must not change then.
        let scripts = TempDir::new_in(self.folder.path()).unwrap().keep();
        let folder = scripts.as_path();
        fs::create_dir_all(folder.join("bound")).unwrap();
        fs::copy(
            self.out().join("native.luau"),
            folder.join("bound/native.luau"),
        )
        .unwrap();
        let library = self.path(&format!(
            "target/{}/{DLL_PREFIX}bound{DLL_SUFFIX}",
            self.subfolder
        ));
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
    project.build_well(&[]);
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
    project.build_well(&[]);
    project.run("assert(bound.double(4) == 8) assert(bound.greeting == nil)");
    project.has_what_module_bindgen_writes("orchard", &dependencies);
}

#[test]
fn scripts_get_alloc() {
    let project = Project::new("alloc", &neoc_module());
    // Older projects find all crates from the top of their own only.
    let manifest = fs::read_to_string(project.path("Cargo.toml")).unwrap();
    project.write("Cargo.toml", &manifest.replace("'2024'", "'2015'"));
    project.build_well(&[]);
    project.run("assert(bound.vec.Vec.new():len() == 0)");
}

/// The crate is optional and on by default, its library has another name than its package and lies beside `Cargo.toml`, and it has more
/// features on another system and more functions with a flag for rustc. The project also uses a crate that links a library of C, beside another
/// one that uses that too: cargo takes it only once.
#[test]
fn scripts_get_what_this_build_of_the_project_has() {
    let other_system = if cfg!(windows) { "unix" } else { "windows" };
    let dependencies = format!(
        "{}\nmy-shop = {{ path = 'shop', default-features = false, optional = true }}\n\
         threads = {{ version = '1', package = 'rayon' }}\nrayon-core = '1'\n\n\
         [target.'cfg({other_system})'.dependencies]\nmy-shop = {{ path = 'shop', features = ['elsewhere'] }}\n\n\
         [features]\ndefault = ['dep:my-shop', 'my-shop/sale']\n",
        neoc_module()
    );
    let mut project = Project::new("market", &dependencies);
    project.rustflags = "--cfg=shelf";
    project.write(
        "shop/Cargo.toml",
        "[package]\nname = 'my-shop'\nversion = '0.1.0'\nedition = '2024'\n\n[lib]\nname = 'market'\npath = 'lib.rs'\n\n\
         [features]\ndefault = ['full']\nfull = []\nsale = []\nelsewhere = []\n",
    );
    project.write(
        "shop/lib.rs",
        "#[cfg(feature = \"sale\")]\npub fn price() -> u32 { 3 }\n\
         #[cfg(feature = \"full\")]\npub fn full_price() -> u32 { 4 }\n\
         #[cfg(feature = \"elsewhere\")]\npub fn far() -> u32 { 5 }\n\
         #[cfg(shelf)]\npub fn shelves() -> u32 { 6 }\n",
    );
    let output = project.build(&["--no-default-features"]);
    assert!(!output.status.success());
    let expected = "the project does not use a crate `market`: run `cargo add market`, or correct its name in build.rs. If it is optional, its feature is not on";
    assert!(stderr(&output).contains(expected), "{}", stderr(&output));

    project.build_well(&[]);
    project.run(
        "assert(bound.price() == 3) assert(bound.shelves() == 6) assert(bound.full_price == nil) assert(bound.far == nil)",
    );

    project.write("shop/lib.rs", "pub fn weight(of: u32) -> u32 { of * 2 }\n");
    project.build_well(&[]);
    project.run("assert(bound.weight(4) == 8) assert(bound.price == nil)");
    let output = project.build(&[]);
    assert!(
        !stderr(&output).contains("Compiling"),
        "nothing changed: {}",
        stderr(&output)
    );
}

/// Cargo builds in a folder that it has for all projects, and with a profile of the project's own.
#[test]
fn scripts_get_what_the_settings_of_cargo_make_of_a_crate() {
    let dependencies = format!(
        "{}\nshop = {{ path = 'shop' }}\n\n[profile.dist]\ninherits = 'release'\ndebug-assertions = true\n",
        neoc_module()
    );
    let mut project = Project::new("shop", &dependencies);
    project.subfolder = "dist";
    project.write(".cargo/config.toml", "[build]\nbuild-dir = 'shared'\n");
    project.write(
        "shop/Cargo.toml",
        "[package]\nname = 'shop'\nversion = '0.1.0'\nedition = '2024'\n",
    );
    project.write(
        "shop/src/lib.rs",
        "#[cfg(debug_assertions)]\npub fn checked() -> u32 { 1 }\n\
         #[cfg(not(debug_assertions))]\npub fn unchecked() -> u32 { 2 }\n",
    );
    project.build_well(&["--profile", "dist"]);
    project.run("assert(bound.checked() == 1) assert(bound.unchecked == nil)");
}

/// `luau-vm`, which is only there to plan, uses `tokio` with more features than a project needs for it.
#[test]
fn scripts_get_tokio_as_the_project_has_it() {
    let tokio = "tokio = { version = '1', default-features = false }";
    let project = Project::new("tokio", &format!("{}\n{tokio}", neoc_module()));
    project.build_well(&[]);
    project.run("assert(bound.time)");
}

#[test]
fn a_project_without_neoc_module_is_told_to_add_it() {
    let output = Project::new("std", "").build(&[]);
    assert!(!output.status.success());
    let expected = "the project needs `neoc-module` in its `dependencies`";
    assert!(stderr(&output).contains(expected), "{}", stderr(&output));
}
