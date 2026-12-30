//! A host with nothing of Lute's or Rust's: only what loads a script, its files, and the native modules that it is allowed. The tests look
//! at what its programs link.
//!
//! Each program runs the script that its first argument names, or the installer beside it if that is `install`. `NEOC_ALLOW` has the native modules that it may load, with commas between them.
//! The script gets its name and what is behind it as `...`, and so do native modules that a program offers them to.

use std::{env, error::Error, ffi::CString, fs, iter, path::Path};

use luau_vm::{NativeOffer, Permissions, Vm};
use neoc_disk::{Disk, StartDirectory};
use neoc_packages::installer;

struct Allowed(String);

impl Permissions for Allowed {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        self.0.split(',').any(|allowed| allowed == module)
    }

    fn ask(&self, module: &str, _: Option<&str>, _: &str) -> Result<(), String> {
        Err(format!("permission denied for {module}"))
    }
}

/// Runs the script, whose native modules get these functions of neoc, or installs packages for a host that has these.
pub fn run(offers: &'static [NativeOffer]) -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1);
    let file = arguments.next().ok_or("which script?")?;
    if file == "install" {
        match installer::run(arguments, "", &NativeOffer::names(offers).join(","))? {}
    }
    let disk = Disk::new(StartDirectory::of_process(), Default::default());
    let path = disk
        .name_of_script(Path::new(&file))
        .ok_or("no such script")?;
    let name = CString::new([b"@", path.as_os_str().as_encoded_bytes()].concat())?;
    let mut vm = Vm::new()?;
    vm.add_require(
        disk,
        &[],
        Allowed(env::var("NEOC_ALLOW").unwrap_or_default()),
    )?;
    vm.offer_to_native_modules(offers);
    let behind: Vec<_> = arguments.collect();
    let of_script: Vec<_> = (iter::once(&file).chain(&behind))
        .map(|text| text.as_encoded_bytes())
        .collect();
    Ok(vm.run_with_arguments(&name, &fs::read(&file)?, &of_script)?)
}
