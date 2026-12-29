//! The native module that `module-bindgen` has made of `orchard`, beside the bindings of the same crate.

#[path = "../generated/bindings.rs"]
mod bindings;

use std::{
    collections::BTreeMap,
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fmt::Debug,
    io::{self, ErrorKind},
    mem::ManuallyDrop,
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

use libloading::Library;
use luau_vm::{ErrorCode, Everything, Files, NativeLibrary, NativeModule, Vm};
use neoc_module::interface::{ENTRY, Entry, Module, kind};

const GENERATED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/generated");

/// The library that cargo builds of the generated source. A test does not have it built by itself.
static LIBRARY: LazyLock<PathBuf> = LazyLock::new(|| {
    // `target`, where cargo puts its `tmp`.
    let target = concat!(env!("CARGO_TARGET_TMPDIR"), "/..");
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args([
        "build",
        "--package",
        "orchard-native",
        "--target-dir",
        target,
    ]);
    let status = cargo.current_dir(env!("CARGO_MANIFEST_DIR")).status();
    assert!(status.unwrap().success(), "the library did not build");
    Path::new(target).join(format!("debug/{DLL_PREFIX}orchard_native{DLL_SUFFIX}"))
});

fn entry() -> Entry {
    // SAFETY: it is the library of this package, which is never unloaded.
    unsafe {
        let library = ManuallyDrop::new(Library::new(&*LIBRARY).unwrap());
        *library.get::<Entry>(ENTRY).unwrap()
    }
}

/// The folder with `native.luau`, where the library of this build takes its place.
struct Generated;

impl Files for Generated {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new(GENERATED).join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        let types = Path::new(GENERATED).join("native.luau");
        (file.components().eq(types.components())).then_some(types)
    }

    fn is_directory(&self, path: &Path) -> bool {
        path.components().eq(Path::new(GENERATED).components())
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        Err(ErrorKind::Unsupported.into())
    }

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(Some(NativeLibrary {
            path: LIBRARY.clone(),
            module_to_allow: "orchard".to_owned(),
            origin: file.display().to_string(),
        }))
    }

    fn load_native(&self, _: &Path) -> Result<NativeModule, String> {
        // SAFETY: `export!` keeps the promises of the interface.
        unsafe { NativeModule::new(entry()()) }
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

/// Runs a script that has the bindings as `bound` and the native module as `native`.
fn run(script: &str) {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Generated, &[bindings::MODULE], Everything)
        .unwrap();
    let script = format!(
        "local bound = require(\"@rust/orchard\")\nlocal native = require(\"./native\")\n{script}"
    );
    vm.run(c"@main.luau", script.as_bytes()).unwrap();
}

#[test]
fn a_script_cannot_tell_the_native_module_from_the_bindings() {
    run(include_str!("same.luau"));
}

#[test]
fn many_large_texts_go_through() {
    run(r#"
        for round = 1, 500 do
            local name = string.rep(tostring(round % 10), 200000)
            assert(native.greeting(name) == bound.greeting(name))
            assert(native.first_word(name .. " and more") == name)
            assert(#native.words(name .. " " .. name) == 2)
            assert(native.reversed(name) == name)
        end
    "#);
}

/// Paths of functions, with the parameters and the result of each.
type Functions<T> = BTreeMap<String, (Vec<T>, T)>;

/// # Safety
/// The module must come from [`entry`].
unsafe fn functions_of(module: &Module, path: &str, all: &mut Functions<u32>) {
    // SAFETY: as above, so the lists are there forever.
    unsafe {
        let name = |text: &neoc_module::interface::Text| {
            format!("{path}{}", str::from_utf8(text.items()).unwrap())
        };
        for function in module.functions.items() {
            let parameters = function.parameters.items().to_vec();
            all.insert(name(&function.name), (parameters, function.result));
        }
        for inner in module.modules.items() {
            functions_of(inner, &format!("{}.", name(&inner.name)), all);
        }
    }
}

/// Those of the table at the end of `native.luau`, which has one line for each function.
fn declared() -> Functions<String> {
    let types = include_str!("../generated/native.luau");
    let (_, table) = types.split_once("\nreturn (nil :: any) :: {\n").unwrap();
    let mut all = Functions::new();
    let mut path: Vec<String> = Vec::new();
    for line in table.lines().map(str::trim) {
        if line.starts_with("---") {
            continue;
        }
        if line.starts_with('}') {
            path.pop();
            continue;
        }
        let (name, of) = line.split_once(": ").expect(line);
        let name = name.trim_start_matches("[\"").trim_end_matches("\"]");
        path.push(name.to_owned());
        if of == "{" {
            continue;
        }
        let (parameters, result) = of.trim_end_matches(',').split_once(" -> ").expect(line);
        let parameters = parameters.trim_start_matches('(').trim_end_matches(')');
        let parameters = parameters.split(", ").filter(|one| !one.is_empty());
        let types = parameters.map(|one| one.split_once(": ").map_or(one, |(_, of)| of));
        let types = types.map(str::to_owned).collect();
        all.insert(path.join("."), (types, result.to_owned()));
        path.pop();
    }
    all
}

/// Whether Luau's types say this for a value of this kind.
fn says(luau: &str, of: u32) -> bool {
    let kinds: &[u32] = match luau {
        "()" => &[kind::NOTHING],
        "boolean" => &[kind::BOOL],
        "string" => &[kind::TEXT, kind::BYTES],
        "{string}" => &[kind::LIST_OF_TEXT, kind::LIST_OF_BYTES],
        "number" => &[
            kind::F64,
            kind::U8,
            kind::U16,
            kind::U32,
            kind::USIZE,
            kind::I8,
            kind::I16,
            kind::I32,
            kind::ISIZE,
        ],
        // A script can also pass a number for one of 64 bits.
        "u64" | "number | u64" => &[kind::U64],
        "i64" | "number | i64" => &[kind::I64],
        "string?" => &[kind::DATA],
        _ => &[],
    };
    kinds.contains(&of)
}

#[test]
fn the_library_has_the_functions_that_native_luau_declares() {
    let mut in_library = Functions::new();
    // SAFETY: `export!` keeps the promises of the interface.
    unsafe { functions_of(&*entry()(), "", &mut in_library) };
    let declared = declared();
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(in_library.keys().collect()),
        names(declared.keys().collect())
    );
    for (name, (parameters, result)) in &declared {
        let (kinds, result_kind) = &in_library[name];
        assert_eq!(parameters.len(), kinds.len(), "{name}");
        for (parameter, of) in parameters.iter().zip(kinds) {
            assert!(says(parameter, *of), "{name} takes {parameter}, not {of}");
        }
        assert!(
            says(result, *result_kind),
            "{name} gives {result}, not {result_kind}"
        );
    }
}

#[derive(Debug)]
struct BadPear(#[allow(dead_code, reason = "only `Debug` reads it")] u32);

/// `neoc_module::Coded` is in native modules where `luau_vm::Coded` is in bindings.
#[test]
fn both_codes_of_an_error_are_the_same() {
    let kinds: [&dyn Debug; 14] = [
        &ErrorKind::NotFound,
        &"NotFound",
        &"two words",
        &"HTTPError { status: 1 }",
        &BadPear(3),
        &Some(BadPear(3)),
        &None::<u8>,
        &Ok::<u8, u8>(1),
        &Err::<u8, u8>(1),
        &true,
        &42,
        &(1, 2),
        &"__",
        &"",
    ];
    for kind in kinds {
        let message = "no pears".to_owned();
        let bound = luau_vm::Coded::of_kind(message.clone(), kind, "fruit_error");
        let native = neoc_module::Coded::of_kind(message, kind, "fruit_error");
        assert_eq!(native.code(), bound.code(), "{kind:?}");
        assert_eq!(native.to_string(), bound.to_string(), "{kind:?}");
    }
    let error = io::Error::other("no plums");
    let bound = luau_vm::Coded::new(&error, "error");
    let native = neoc_module::Coded::new(&error, "error");
    assert_eq!(
        (native.code(), native.to_string()),
        (bound.code(), bound.to_string())
    );
}
