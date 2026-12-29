//! The native module that `module-bindgen` has made of `orchard`, beside the bindings of the same crate.

#[path = "../generated/bindings.rs"]
mod bindings;

use std::{
    collections::BTreeMap,
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    ffi::CString,
    fmt::Debug,
    fs,
    io::{self, ErrorKind},
    mem::ManuallyDrop,
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};

use libloading::Library;
use luau_vm::{ErrorCode, Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use neoc_module::interface::{ENTRY, Entry, Module, kind};
use tempfile::TempDir;

const TYPES: &str = include_str!("../generated/native.luau");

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

/// Runs a script that has the bindings as `bound` and the native module as `native`, which it finds on the disk as with `neoc`.
fn run(script: &str) {
    let folder = TempDir::new().unwrap();
    let package = folder.path().join("orchard");
    fs::create_dir(&package).unwrap();
    fs::write(package.join("native.luau"), TYPES).unwrap();
    fs::copy(&*LIBRARY, package.join(format!("native{DLL_SUFFIX}"))).unwrap();
    let file = folder.path().join("main.luau");
    let script = format!(
        "local bound = require(\"@rust/orchard\")\nlocal native = require(\"./orchard/native\")\n{script}"
    );
    fs::write(&file, &script).unwrap();

    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let name = disk.name_of_script(&file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[bindings::MODULE], Everything)
        .unwrap();
    vm.run(&name, script.as_bytes()).unwrap();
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

/// Paths of functions, with what there is for each.
type Functions<T> = BTreeMap<String, T>;

/// The kinds of the parameters and of the result.
type Kinds = (Vec<u32>, u32);

/// The types of the parameters and of the result, for each signature.
type Signatures = Vec<(Vec<String>, String)>;

/// # Safety
/// The module must come from [`entry`].
unsafe fn functions_of(module: &Module, path: &str, all: &mut Functions<Kinds>) {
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

/// Those of the table at the end of `native.luau`, which has one line for each function. A function with several signatures
/// has each in parentheses, with `&` between them.
fn declared() -> Functions<Signatures> {
    let (_, table) = TYPES.split_once("\nreturn (nil :: any) :: {\n").unwrap();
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
        let of = of.trim_end_matches(',');
        let signatures: Vec<&str> = if of.starts_with("((") {
            let of = of.strip_prefix('(').and_then(|of| of.strip_suffix(')'));
            of.expect(line).split(") & (").collect()
        } else {
            vec![of]
        };
        let signatures = signatures.iter().map(|signature| {
            let (parameters, result) = signature.split_once(" -> ").expect(line);
            let parameters = parameters.trim_start_matches('(').trim_end_matches(')');
            let parameters = parameters.split(", ").filter(|one| !one.is_empty());
            let types = parameters.map(|one| one.split_once(": ").map_or(one, |(_, of)| of));
            (types.map(str::to_owned).collect(), result.to_owned())
        });
        all.insert(path.join("."), signatures.collect());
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
        // A list that a script passes is plain data.
        "{string}" => &[kind::LIST_OF_TEXT, kind::LIST_OF_BYTES, kind::DATA],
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
        // What can be left out, and can be `nil`.
        "number?" | "boolean?" | "string?" | "{string}?" => &[kind::DATA],
        _ => &[],
    };
    kinds.contains(&of)
}

/// Whether this kind is that of a place with these types, one for each signature. Where they differ, or one does not have
/// the place, it is plain data.
fn says_all(types: &[Option<&String>], of: u32) -> bool {
    match types {
        [Some(first), others @ ..] if others.iter().all(|other| *other == Some(*first)) => {
            says(first, of)
        }
        _ => of == kind::DATA,
    }
}

/// The functions that `orchard` has on some systems only, and not on this one.
fn absent() -> Vec<&'static str> {
    let of_some = [
        ("drive_of", cfg!(windows)),
        ("graft", cfg!(unix)),
        ("pond.frogs", cfg!(target_os = "linux")),
    ];
    let absent = of_some.into_iter().filter(|(_, is_here)| !is_here);
    absent.map(|(name, _)| name).collect()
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
    assert_eq!(declared["same"].len(), 2);
    // `native.luau` has both signatures of `store`, and each system has one of them.
    let mut here = declared.clone();
    let of_this_system = if cfg!(windows) { "string" } else { "number" };
    let store = here.get_mut("store").unwrap();
    store.retain(|(parameters, _)| parameters[..] == [of_this_system]);
    for (name, signatures) in &here {
        let (kinds, result_kind) = &in_library[name];
        if absent().contains(&name.as_str()) {
            // It only says where the function is.
            assert_eq!(
                (&kinds[..], *result_kind),
                (&[][..], kind::NOTHING),
                "{name}"
            );
            continue;
        }
        let most = signatures.iter().map(|(parameters, _)| parameters.len());
        assert_eq!(most.max(), Some(kinds.len()), "{name}");
        for (place, of) in kinds.iter().enumerate() {
            let types: Vec<_> = signatures
                .iter()
                .map(|(parameters, _)| parameters.get(place))
                .collect();
            assert!(says_all(&types, *of), "{name} takes {types:?}, not {of}");
        }
        let results: Vec<_> = signatures.iter().map(|(_, result)| Some(result)).collect();
        assert!(
            says_all(&results, *result_kind),
            "{name} gives {results:?}, not {result_kind}"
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
