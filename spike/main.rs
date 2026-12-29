//! Linux proof of concept. Reuse the real CLI loader and installer.
#[path = "../crates/neoc-cli/src/install.rs"]
mod install;
#[path = "../crates/neoc-cli/src/native.rs"]
mod native;
#[path = "../crates/neoc-cli/src/start_directory.rs"]
#[allow(dead_code)]
mod start_directory;

use luau_vm::{Files, NativeLibrary, NativeModule, Permissions, Vm};
use start_directory::StartDirectory;
use std::{
    env,
    ffi::CString,
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

type Outcome<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[global_allocator]
static ALLOCATOR: luau_vm::CountingAllocator = luau_vm::CountingAllocator;

struct Disk(StartDirectory, native::NativeOrigins);
impl Files for Disk {
    fn bare_packages(&self) -> bool {
        true
    }
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.0.locate(name)
    }
    fn name(&self, file: &Path) -> PathBuf {
        file.into()
    }
    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        file.is_file().then(|| file.canonicalize().ok())?
    }
    fn is_directory(&self, path: &Path) -> bool {
        path.is_dir()
    }
    fn is_link(&self, path: &Path) -> bool {
        path.is_symlink()
    }
    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.0.read(file)
    }
    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        native::find_and_reserve(file, Path::to_owned, &self.0, &self.1)
    }
    fn load_native(&self, path: &Path) -> Result<NativeModule, String> {
        native::load(path)
    }
    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        file.ancestors()
            .skip(1)
            .find(|p| neoc_packages::is_package(p))
            .map(Path::to_owned)
    }
}
struct Allow(String);
impl Permissions for Allow {
    fn is_allowed(&self, name: &str) -> bool {
        self.0
            .split(',')
            .map(str::trim)
            .any(|n| !n.is_empty() && n == name)
    }
    fn ask(&self, name: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        Err(format!("permission denied for {name}"))
    }
}

fn main() -> Outcome<ExitCode> {
    let mut args = env::args_os().skip(1);
    let file = args.next().ok_or("expected script or install")?;
    if file == "install" {
        return install::run(args, Some(""));
    }
    std::thread::Builder::new()
        .stack_size(Vm::STACK_SIZE)
        .spawn(move || run(Path::new(&file)))?
        .join()
        .map_err(|_| "VM thread panicked")?
}

fn run(file: &Path) -> Outcome<ExitCode> {
    let disk = Disk(StartDirectory::of_process(), Default::default());
    let path = disk.0.path_of_script(file).ok_or("cannot locate script")?;
    let source = fs::read(file)?;
    let name = CString::new([b"@", path.as_os_str().as_encoded_bytes()].concat())?;
    let mut vm = Vm::new()?;
    vm.add_require(disk, &[], Allow(env::var("NEOC_ALLOW").unwrap_or_default()))?;
    vm.run(&name, &source).map_err(|e| format!("{e:?}"))?;
    Ok(ExitCode::SUCCESS)
}
