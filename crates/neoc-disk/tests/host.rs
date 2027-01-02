//! A host of its own, which has nothing but the disk. Each test runs in a process of its own, because it changes the
//! current directory, and one the home folder.

use std::{env, ffi::CString, fs, path::Path, process::Command};

use luau_vm::{Files, Permissions, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use tempfile::TempDir;

/// The folder of the test, in the process that runs it.
const FOLDER: &str = "NEOC_DISK_TEST_FOLDER";

/// Runs the test with this name again, in a process of its own, in an empty folder, which
/// `body` gets.
fn in_a_process(test: &str, body: fn(&Path)) {
    if let Some(folder) = env::var_os(FOLDER) {
        return body(Path::new(&folder));
    }
    let folder = TempDir::new().unwrap();
    run_again(
        test,
        folder.path(),
        Command::new(env::current_exe().unwrap()),
    );
}

fn run_again(test: &str, folder: &Path, mut program: Command) {
    program.args([test, "--exact", "--nocapture"]);
    program.current_dir(folder).env(FOLDER, folder);
    let output = program.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}{stderr}");
    // Without a test of this name, nothing would run, and that is a success too.
    assert!(stdout.contains("1 passed"), "{stdout}{stderr}");
}

fn write(file: impl AsRef<Path>, text: &str) {
    fs::create_dir_all(file.as_ref().parent().unwrap_or(Path::new(""))).unwrap();
    fs::write(file, text).unwrap();
}

/// May load the native modules with these names. Spaces around them do not matter.
struct Grants(&'static str);

impl Permissions for Grants {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        self.0.split(',').any(|name| name.trim() == module)
    }

    fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        Err(format!("permission denied for module `{module}`"))
    }
}

fn disk() -> Disk {
    Disk::new(StartDirectory::of_process(), NativeOrigins::default())
}

/// Runs this script as `neoc` would, from the current directory.
fn run(script: &str, grants: &'static str) -> Result<(), String> {
    run_on(disk(), script, grants)
}

fn run_on(disk: Disk, script: &str, grants: &'static str) -> Result<(), String> {
    let file = Path::new(script);
    let source = fs::read(file).unwrap();
    let name = disk.name_of_script(file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[], Grants(grants)).unwrap();
    vm.run(&name, &source).map_err(|error| error.to_string())
}

#[test]
fn an_alias_can_lead_to_the_home_folder() {
    const TEST: &str = "an_alias_can_lead_to_the_home_folder";
    if env::var_os(FOLDER).is_some() {
        write("shared/pears.luau", "return 3");
        write(
            "project/.luaurc",
            r#"{ "aliases": { "home": "~/shared" } }"#,
        );
        write("project/main.luau", "assert(require('@home/pears') == 3)");
        env::set_current_dir("project").unwrap();
        run("main.luau", "").unwrap();
        return;
    }
    let folder = TempDir::new().unwrap();
    let folder = folder.path();
    let mut program = Command::new(env::current_exe().unwrap());
    program.env("HOME", folder).env("USERPROFILE", folder);
    run_again(TEST, folder, program);
}

#[test]
fn a_host_can_let_scripts_leave_out_the_at_sign() {
    in_a_process("a_host_can_let_scripts_leave_out_the_at_sign", |_| {
        write(".luaurc", r#"{ "aliases": { "pears": "./fruit" } }"#);
        write("fruit/init.luau", "return {}");
        write("main.luau", "assert(require('pears') == require('@pears'))");
        run_on(disk().with_bare_packages(), "main.luau", "").unwrap();
        assert!(run("main.luau", "").is_err());
    });
}

#[cfg(unix)]
#[test]
fn an_entry_script_that_is_a_link_loads_the_files_next_to_the_link() {
    in_a_process(
        "an_entry_script_that_is_a_link_loads_the_files_next_to_the_link",
        |_| {
            write("far/main.luau", "assert(require('./pears') == 'near')");
            write("far/pears.luau", "return 'far'");
            write("pears.luau", "return 'near'");
            std::os::unix::fs::symlink("far/main.luau", "main.luau").unwrap();
            run("main.luau", "").unwrap();
        },
    );
}

#[cfg(unix)]
#[test]
fn links_lead_to_modules_and_folders() {
    in_a_process("links_lead_to_modules_and_folders", |_| {
        use std::os::unix::fs::symlink;

        write("fruit/pears.luau", "return {}");
        write("fruit/init.luau", "return 5");
        symlink("fruit", "shop").unwrap();
        symlink("fruit/pears.luau", "apples.luau").unwrap();
        write(
            "main.luau",
            "local pears = require('./fruit/pears')
            assert(require('./apples') == pears and require('./shop/pears') == pears)
            assert(require('./shop') == 5)",
        );
        run("main.luau", "").unwrap();
    });
}

/// The system follows a link before the `..` behind it, but `require` takes away the name before it.
#[cfg(unix)]
#[test]
fn a_parent_behind_a_link_is_found_as_neoc_finds_it() {
    in_a_process("a_parent_behind_a_link_is_found_as_neoc_finds_it", |_| {
        write("real/sub/apples.luau", "return 1");
        write("real/pears.luau", "return 'real'");
        write("pears.luau", "return 'near'");
        std::os::unix::fs::symlink("real/sub", "link").unwrap();
        // In the path of the entry script, the system says where a `..` leads.
        write("real/main.luau", "assert(require('./pears') == 'real')");
        run("link/../main.luau", "").unwrap();
        write("main.luau", "assert(require('./link/../pears') == 'near')");
        run("main.luau", "").unwrap();
    });
}

/// Root may search every folder, so as root the test runs as `nobody`.
#[cfg(unix)]
#[test]
fn files_are_found_below_a_folder_that_the_user_may_not_search() {
    use std::os::unix::{
        fs::{PermissionsExt, chown},
        process::CommandExt,
    };

    const NOBODY: u32 = 65534;
    const TEST: &str = "files_are_found_below_a_folder_that_the_user_may_not_search";

    let permissions = fs::Permissions::from_mode;
    if let Some(folder) = env::var_os(FOLDER) {
        let folder = Path::new(&folder);
        let project = folder.join("locked/project");
        write(project.join("pears.luau"), "return 3");
        write(project.join("fruit/init.luau"), "return 5");
        write(
            project.join(".luaurc"),
            r#"{ "aliases": { "all": "./fruit" } }"#,
        );
        std::os::unix::fs::symlink("pears.luau", project.join("apples.luau")).unwrap();
        write(
            project.join("main.luau"),
            "assert(require('./pears') == 3)
            assert(require('./fruit') == 5)
            assert(require('@all') == 5)
            assert(require('./apples') == 3)",
        );
        std::os::unix::fs::symlink("main.luau", project.join("start.luau")).unwrap();
        env::set_current_dir(&project).unwrap();
        fs::set_permissions(folder.join("locked"), permissions(0)).unwrap();
        let by_full_path = fs::metadata(project.join("pears.luau"));
        let results = ["main.luau", "start.luau"].map(|script| run(script, ""));
        // So that the folder can be removed.
        fs::set_permissions(folder.join("locked"), permissions(0o700)).unwrap();
        // Else the results would show nothing.
        let denied = by_full_path.unwrap_err();
        assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(results, [Ok(()), Ok(())]);
        return;
    }

    let folder = TempDir::new().unwrap();
    let folder = folder.path();
    let mut program = env::current_exe().unwrap();
    // Kept until the test is over.
    let copy;
    let as_nobody = rustix::process::geteuid().is_root();
    if as_nobody {
        // `nobody` may not reach the folder that cargo builds into, and must own the one of the test.
        copy = TempDir::new().unwrap();
        fs::set_permissions(copy.path(), permissions(0o755)).unwrap();
        fs::copy(&program, copy.path().join("host")).unwrap();
        program = copy.path().join("host");
        chown(folder, Some(NOBODY), Some(NOBODY)).unwrap();
    }
    let mut command = Command::new(program);
    if as_nobody {
        command.uid(NOBODY).gid(NOBODY).env("TMPDIR", folder);
    }
    run_again(TEST, folder, command);
}

/// The example `pears` of `neoc-module`, built as `neoc-cli` builds it for its features.
fn build_pears() -> std::path::PathBuf {
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join("..");
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args([
        "build",
        "--release",
        "--package",
        "neoc-module",
        "--example",
        "pears",
    ]);
    cargo.arg("--target-dir").arg(&target);
    let status = cargo
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .status()
        .unwrap();
    assert!(status.success(), "the module did not build");
    let name = format!(
        "{}pears{}",
        env::consts::DLL_PREFIX,
        env::consts::DLL_SUFFIX
    );
    target.join("release/examples").join(name)
}

fn is_loaded(library: &Path) -> bool {
    let maps = fs::read_to_string("/proc/self/maps").unwrap();
    maps.contains(library.to_str().unwrap())
}

#[test]
fn a_native_module_is_not_loaded_without_a_grant() {
    const TEST: &str = "a_native_module_is_not_loaded_without_a_grant";
    in_a_process(TEST, |folder| {
        let library = folder.canonicalize().unwrap().join("pears");
        let library = library.join(neoc_module::files::library());
        write("pears/native.luau", "return {}");
        fs::copy(build_pears(), &library).unwrap();
        write(
            "main.luau",
            "assert(require('./pears/native').count() == 3)",
        );

        let refused = run("main.luau", "plums").unwrap_err();
        assert!(
            refused.contains("permission denied for module `pears`"),
            "{refused}"
        );
        if cfg!(target_os = "linux") {
            assert!(!is_loaded(&library));
        }
        run("main.luau", " plums , pears ").unwrap();
        if cfg!(target_os = "linux") {
            assert!(is_loaded(&library));
        }
    });
}

/// Where cargo has built the library, as the attribute `neoc_module::module` says it.
#[test]
fn a_library_can_be_elsewhere_but_not_for_a_package() {
    const TEST: &str = "a_library_can_be_elsewhere_but_not_for_a_package";
    in_a_process(TEST, |_| {
        let installed = "neoc_packages/github.com/example/pears@v1.2.0/pears";
        write("built/libpears.so", "");
        for folder in ["target/neoc/pears", installed] {
            write(Path::new(folder).join("native.luau"), "return {}");
        }
        let find = |folder: &str, location: &str| {
            let folder = Path::new(folder);
            write(folder.join(neoc_module::files::LOCATION), location);
            let types = folder.join("native.luau").canonicalize().unwrap();
            let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
            let found = disk.native_library(&types);
            found.map(|library| library.map(|library| library.path))
        };
        let built = Path::new("built/libpears.so").canonicalize().unwrap();
        let number = "00000000000000ff";
        let right = format!("../../../built/libpears.so\n{number}\n");
        assert_eq!(find("target/neoc/pears", &right), Ok(Some(built.clone())));
        let full = format!("{}\n{number}\n", built.display());
        assert_eq!(find("target/neoc/pears", &full), Ok(Some(built)));
        // A package could name any library of the system.
        assert_eq!(find(installed, &full), Ok(None));
        for broken in ["", "../../../built/libpears.so\n", "libgone.so\nff\n"] {
            let error = find("target/neoc/pears", broken).unwrap_err();
            assert!(error.contains("Run `cargo build`"), "{error}");
        }
    });
}

/// The sources of the modules `pears` in these two packages, as a host sees them that has found both.
fn sources_of(packages: [&str; 2]) -> [Vec<u8>; 2] {
    let origins = NativeOrigins::default();
    let disk = Disk::new(StartDirectory::of_process(), origins.clone());
    let shown = packages.map(|package| {
        let folder = Path::new("neoc_packages").join(package).join("pears");
        write(folder.join("native.luau"), "return {}");
        write(folder.join(neoc_module::files::library()), "");
        let types = folder.join("native.luau").canonicalize().unwrap();
        disk.native_library(&types).unwrap().unwrap().origin
    });
    shown.map(|shown| origins.source_of("pears", &shown).unwrap())
}

#[test]
fn a_host_can_tell_the_sources_of_one_name() {
    const TEST: &str = "a_host_can_tell_the_sources_of_one_name";
    in_a_process(TEST, |_| {
        let [one, other] = sources_of([
            "github.com/example/pears@v1.2.0",
            "github.com/example/pears@v1.3.0",
        ]);
        assert_eq!(one, other);
        let [one, other] = sources_of([
            "other/pears/pears@0123456789abcdef",
            "other/pears/pears@fedcba9876543210",
        ]);
        assert_ne!(one, other);
    });
}
