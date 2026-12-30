//! VMs whose modules are libraries of the tests, loaded from no file.

use std::{
    cell::RefCell,
    ffi::c_void,
    io,
    path::{Path, PathBuf},
};

use neoc_module::{
    Libraries,
    interface::{self, List, flag, kind, v2},
};

use super::{TASK, keep, keep_all, module_of, no_call};
use crate::{Everything, Files, NativeLibrary, NativeModule, NativeOffer, Vm};

/// The interface by which a test loads a library.
#[derive(Clone, Copy)]
pub(super) enum Load {
    V1(&'static interface::Module),
    V2(&'static v2::Library),
}

/// Each file is one of these libraries, or else of these sources, by its name.
struct Shop {
    libraries: Vec<(&'static str, Load)>,
    sources: &'static [(&'static str, &'static str)],
}

impl Shop {
    fn library(&self, file: &Path) -> Option<Load> {
        let name = file.file_stem()?.to_str()?;
        let found = self.libraries.iter().find(|(known, _)| *known == name);
        found.map(|(_, library)| *library)
    }

    fn source(&self, file: &Path) -> Option<&'static str> {
        let name = file.file_stem()?.to_str()?;
        let found = self.sources.iter().find(|(known, _)| *known == name);
        found.map(|(_, source)| *source)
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
        let is_here = self.library(file).is_some() || self.source(file).is_some();
        (is_types && is_here).then(|| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/shop")
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        let source = self.source(file);
        Ok(source
            .expect("a library takes the place of its file")
            .into())
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(self.library(file).map(|_| NativeLibrary {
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

const VMS: crate::Module = crate::Module {
    name: c"@lute/vm",
    functions: crate::vm_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

const TIME: crate::Module = crate::Module {
    name: c"@lute/time",
    functions: crate::time_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

const LUAU: crate::Module = crate::Module {
    name: c"@neoc/luau",
    functions: crate::luau_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

thread_local! {
    pub(super) static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// With every function of neoc for them.
pub(super) fn vm_with(libraries: Vec<(&'static str, Load)>) -> Vm {
    let mut vm = vm_without_offers(libraries);
    vm.offer_to_native_modules(NativeOffer::ALL);
    vm
}

pub(super) fn vm_without_offers(libraries: Vec<(&'static str, Load)>) -> Vm {
    vm_with_sources(libraries, &[])
}

/// Also without offers.
pub(super) fn vm_with_sources(
    libraries: Vec<(&'static str, Load)>,
    sources: &'static [(&'static str, &'static str)],
) -> Vm {
    let mut vm = Vm::new().unwrap();
    let shop = Shop { libraries, sources };
    vm.add_require(shop, &[TASK, REQUESTS, VMS, TIME, LUAU], Everything)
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

/// A function as a library could describe it by hand, for either interface.
#[derive(Clone, Copy)]
pub(super) struct Shape {
    pub name: &'static str,
    pub parameters: &'static [u32],
    pub result: u32,
    pub flags: u32,
}

impl Shape {
    /// As [`flag::FROM_NEOC`] asks for it.
    pub const fn of_neoc(name: &'static str) -> Self {
        Self {
            name,
            parameters: &[],
            result: kind::NOTHING,
            flags: flag::FROM_NEOC,
        }
    }

    pub fn v1(self) -> Load {
        let functions = keep([interface::Function {
            name: List::new(self.name.as_bytes()),
            parameters: List::new(self.parameters),
            result: self.result,
            flags: self.flags,
            call: no_call,
        }]);
        Load::V1(module_of(functions))
    }

    fn function_v2(self, result_object: u32) -> v2::Function {
        let value = |kind| v2::Value { kind, object: 0 };
        let parameters = self.parameters.iter().map(|kind| value(*kind)).collect();
        v2::Function {
            name: List::new(self.name.as_bytes()),
            parameters: List::new(keep_all(parameters)),
            result: v2::Value {
                kind: self.result,
                object: result_object,
            },
            flags: self.flags,
            call: no_call,
        }
    }

    pub fn v2(self, result_object: u32) -> Load {
        library_of(vec![self.function_v2(result_object)], Vec::new())
    }

    /// As the method of a type.
    pub fn method(self) -> Load {
        unsafe extern "C" fn free(_: *mut c_void) {}
        let kind = v2::ObjectType {
            name: List::new(b"Pear"),
            methods: List::new(keep_all(vec![self.function_v2(0)])),
            flags: 0,
            free,
        };
        library_of(Vec::new(), vec![kind])
    }
}

fn library_of(functions: Vec<v2::Function>, types: Vec<v2::ObjectType>) -> Load {
    let library = v2::Library {
        module: v2::Module {
            name: List::new(b""),
            functions: List::new(keep_all(functions)),
            modules: List::new(&[]),
        },
        types: List::new(keep_all(types)),
    };
    // Kept by leaking, because a type has a function, which is why it could not be shared between threads.
    Load::V2(keep_all(vec![library]).first().expect("one library"))
}
