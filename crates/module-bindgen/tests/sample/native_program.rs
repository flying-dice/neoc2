//! A program that runs `main.luau` as `neoc` does, so that it can require a native module on the disk.

use std::{env, error::Error, ffi::CString, fs};

use luau_vm::{Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};

fn main() -> Result<(), Box<dyn Error>> {
    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let file = env::current_dir()?.join("main.luau");
    let name = disk.name_of_script(&file).ok_or("the script has no name")?;
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat())?;
    let mut vm = Vm::new()?;
    vm.add_require(disk, &[], Everything)?;
    vm.run(&name, &fs::read(file)?)?;
    Ok(())
}
