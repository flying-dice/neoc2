//! VMs whose modules are libraries of the tests, loaded from no file.

use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
};

use neoc_module::{Libraries, interface, interface::v2};

use super::TASK;
use crate::{Everything, Files, NativeLibrary, NativeModule, Vm};

/// The interface by which a test loads a library.
#[derive(Clone, Copy)]
pub(super) enum Load {
    V1(&'static interface::Module),
    V2(&'static v2::Library),
}

/// Each file is one of these libraries, by its name.
struct Shop(Vec<(&'static str, Load)>);

impl Shop {
    fn library(&self, file: &Path) -> Option<Load> {
        let name = file.file_stem()?.to_str()?;
        let found = self.0.iter().find(|(known, _)| *known == name);
        found.map(|(_, library)| *library)
    }
}

impl Files for Shop {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/shop").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        let is_types = file
            .extension()
            .is_some_and(|extension| extension == "luau");
        (is_types && self.library(file).is_some()).then(|| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/shop")
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        unreachable!("the library takes the place of the file")
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(Some(NativeLibrary {
            path: file.with_extension("so"),
            module_to_allow: "shelf".to_owned(),
            origin: "shelf/native.luau".to_owned(),
        }))
    }

    fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
        // SAFETY: the tests make libraries as the interface says.
        match self.library(library).expect("it has a file") {
            Load::V1(module) => unsafe { NativeModule::new(module) },
            Load::V2(library) => unsafe { NativeModule::new_v2(library) },
        }
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

const REQUESTS: crate::Module = crate::Module {
    name: c"@neoc/requests",
    functions: crate::request_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

thread_local! {
    pub(super) static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn vm_with(libraries: Vec<(&'static str, Load)>) -> Vm {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Shop(libraries), &[TASK, REQUESTS], Everything)
        .unwrap();
    vm.offer(c"note", |text: &str| {
        NOTES.with_borrow_mut(|notes| notes.push(text.to_owned()));
    })
    .unwrap();
    vm
}

pub(super) fn run_in(vm: &mut Vm, script: &str) -> Result<(), String> {
    let script = format!("local native = require('./native') {script}");
    vm.run(c"@main.luau", script.as_bytes())
}

/// With the second interface, in a VM of its own, which has ended when this returns.
pub(super) fn run(libraries: Libraries, script: &str) -> Result<(), String> {
    run_in(
        &mut vm_with(vec![("native", Load::V2(libraries.v2))]),
        script,
    )
}
