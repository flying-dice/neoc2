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
    process::{Command, Output},
    sync::LazyLock,
};

use libloading::Library;
use luau_vm::{ErrorCode, Everything, Vm};
use neoc_disk::{Disk, NativeOrigins, StartDirectory};
use neoc_module::interface::{ENTRY, Entry, Module, kind, v2};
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

/// An [`Entry`] or a [`v2::Entry`] of the library, by its name.
fn entry<T: Copy>(name: &str) -> T {
    // SAFETY: it is the library of this package, which is never unloaded, and each name is asked for with its type.
    unsafe {
        let library = ManuallyDrop::new(Library::new(&*LIBRARY).unwrap());
        *library.get::<T>(name).unwrap()
    }
}

/// A folder with the native module as a package has it: `orchard/native`, with its types.
fn folder_with_module() -> TempDir {
    let folder = TempDir::new().unwrap();
    let package = folder.path().join("orchard");
    fs::create_dir(&package).unwrap();
    fs::write(package.join("native.luau"), TYPES).unwrap();
    fs::copy(&*LIBRARY, package.join(format!("native{DLL_SUFFIX}"))).unwrap();
    folder
}

/// Runs a script that finds the native module on the disk as with `neoc`, and has the bindings as `@rust/orchard`.
fn execute(script: &str) {
    let folder = folder_with_module();
    let file = folder.path().join("main.luau");
    fs::write(&file, script).unwrap();

    let disk = Disk::new(StartDirectory::of_process(), NativeOrigins::default());
    let name = disk.name_of_script(&file).unwrap();
    let name = CString::new([b"@", name.as_os_str().as_encoded_bytes()].concat()).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(disk, &[bindings::MODULE], Everything)
        .unwrap();
    vm.run(&name, script.as_bytes()).unwrap();
}

/// Runs a script that has the bindings as `bound` and the native module as `native`.
fn run(script: &str) {
    execute(&format!(
        "local bound = require(\"@rust/orchard\")\nlocal native = require(\"./orchard/native\")\n{script}"
    ));
}

/// What Luau's type checker says about a script beside the native module.
fn check_types(script: &str) -> Output {
    let folder = folder_with_module();
    fs::write(folder.path().join("main.luau"), script).unwrap();
    let mut checker = Command::new(env!("CARGO"));
    checker.args(["run", "--quiet", "--locked", "--package=luau-analyze"]);
    checker.arg("--manifest-path");
    checker.arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"));
    checker.args(["--", "main.luau"]).current_dir(folder.path());
    checker.output().unwrap()
}

#[test]
fn the_types_of_objects_say_what_the_library_does() {
    let script = include_str!("typed.luau");
    let output = check_types(script);
    assert!(output.status.success(), "{output:?}");
    execute(script);
}

#[test]
fn the_checker_refuses_what_an_object_does_not_have() {
    let output = check_types(include_str!("wrong.luau"));
    assert!(!output.status.success(), "{output:?}");
    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8(printed).unwrap();
    let lines = printed
        .lines()
        .filter_map(|line| line.strip_prefix("./main.luau(")?.split(',').next());
    let mut lines: Vec<_> = lines.collect();
    lines.dedup();
    assert_eq!(lines, ["4", "5", "6"], "{printed}");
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

/// A value of the second interface, with the name of its type if it is an object.
#[derive(Debug)]
struct InLibrary {
    kind: u32,
    object: Option<String>,
}

/// The functions of a table of the second interface, or the methods of a type.
///
/// # Safety
/// The functions must come from `types`' library, from [`entry`].
unsafe fn described(
    functions: &[v2::Function],
    path: &str,
    types: &[v2::ObjectType],
    all: &mut Functions<InLibrary>,
) {
    // SAFETY: as above, so the lists are there forever.
    unsafe {
        let value = |value: &v2::Value| {
            let is_object =
                [kind::OBJECT, kind::OBJECT_TO_CHANGE, kind::OBJECT_TO_TAKE].contains(&value.kind);
            let object = is_object.then(|| text(&types[value.object as usize].name));
            InLibrary {
                kind: value.kind,
                object,
            }
        };
        for function in functions {
            let parameters = function.parameters.items().iter().map(value).collect();
            let name = format!("{path}{}", text(&function.name));
            all.insert(name, (parameters, value(&function.result)));
        }
    }
}

/// # Safety
/// The text must come from [`entry`].
unsafe fn text(text: &neoc_module::interface::Text) -> String {
    // SAFETY: as above.
    String::from_utf8(unsafe { text.items() }.to_vec()).unwrap()
}

/// # Safety
/// The module must be that of `types`' library, from [`entry`].
unsafe fn tables_of(
    module: &v2::Module,
    path: &str,
    types: &[v2::ObjectType],
    all: &mut Functions<InLibrary>,
) {
    // SAFETY: as above.
    unsafe {
        described(module.functions.items(), path, types, all);
        for inner in module.modules.items() {
            let path = format!("{path}{}.", text(&inner.name));
            tables_of(inner, &path, types, all);
        }
    }
}

/// What `native.luau` says: the functions of the table at its end, and the methods of each type.
#[derive(Default)]
struct Declared {
    functions: Functions<String>,
    types: BTreeMap<String, Functions<String>>,
}

/// The lines of a table up to its end, which has one line for each function. A table that has a name of its own is in `named`.
fn declared_table<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    path: &str,
    named: &BTreeMap<&str, Functions<String>>,
    all: &mut Functions<String>,
) {
    while let Some(line) = lines.next() {
        if line.starts_with("---") {
            continue;
        }
        if line.starts_with('}') {
            return;
        }
        let (name, of) = line.split_once(": ").expect(line);
        let name = name.trim_start_matches("[\"").trim_end_matches("\"]");
        let name = format!("{path}{name}");
        let of = of.trim_end_matches(',');
        if of == "{" {
            declared_table(lines, &format!("{name}."), named, all);
        } else if let Some(table) = named.get(of) {
            let inside = table.iter();
            all.extend(inside.map(|(one, signature)| (format!("{name}.{one}"), signature.clone())));
        } else {
            let (parameters, result) = of.split_once(" -> ").expect(line);
            let parameters = parameters.trim_start_matches('(').trim_end_matches(')');
            let parameters = parameters.split(", ").filter(|one| !one.is_empty());
            let types = parameters.map(|one| one.split_once(": ").map_or(one, |(_, of)| of));
            let types = types.map(str::to_owned).collect();
            all.insert(name, (types, result.to_owned()));
        }
    }
}

fn declared() -> Declared {
    // Before it are the types that every such file has.
    let (_, own) = TYPES.split_once("\ntype item = ").unwrap();
    let mut lines = own.lines().skip(1).map(str::trim);
    let mut declared = Declared::default();
    let mut named = BTreeMap::new();
    while let Some(line) = lines.next() {
        if let Some(of) = line.strip_prefix("export type ") {
            let (name, _) = of.split_once(' ').expect(line);
            let mut methods = Functions::new();
            let brand = lines.next().expect(name);
            assert!(brand.starts_with("[\"@type\"]: "), "{brand}");
            match lines.next() {
                Some("__index: {") => {
                    declared_table(&mut lines, "", &named, &mut methods);
                    assert_eq!(lines.next(), Some("}))"), "{name}");
                }
                end => assert_eq!(end, Some("}))"), "{name}"),
            }
            declared.types.insert(name.to_owned(), methods);
        } else if let Some(table) = line.strip_prefix("type ") {
            let (name, _) = table.split_once(' ').expect(line);
            let mut functions = Functions::new();
            declared_table(&mut lines, "", &named, &mut functions);
            named.insert(name, functions);
        } else if line.starts_with("return ") {
            declared_table(&mut lines, "", &named, &mut declared.functions);
        }
    }
    declared
}

/// Whether Luau's types say this for a value of this kind.
fn says(luau: &str, of: &InLibrary) -> bool {
    if let Some(object) = &of.object {
        // No two types of `orchard` have one name, so the file calls each by its own.
        return luau == object;
    }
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
    kinds.contains(&of.kind)
}

/// Both have the same functions, with the same types.
fn assert_same(declared: &Functions<String>, in_library: &Functions<InLibrary>, of: &str) {
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(in_library.keys().collect()),
        names(declared.keys().collect()),
        "{of}"
    );
    for (name, (parameters, result)) in declared {
        let (values, result_value) = &in_library[name];
        assert_eq!(parameters.len(), values.len(), "{of}{name}");
        for (parameter, value) in parameters.iter().zip(values) {
            assert!(
                says(parameter, value),
                "{of}{name} takes {parameter}, not {value:?}"
            );
        }
        assert!(
            says(result, result_value),
            "{of}{name} gives {result}, not {result_value:?}"
        );
    }
}

#[test]
fn the_library_has_the_functions_that_native_luau_declares() {
    let declared = declared();
    let mut functions = Functions::new();
    let mut types = BTreeMap::new();
    let mut in_first_interface = Functions::new();
    // SAFETY: `export!` keeps the promises of the interface.
    unsafe {
        let library = &*entry::<v2::Entry>(v2::ENTRY)();
        let of_library = library.types.items();
        tables_of(&library.module, "", of_library, &mut functions);
        for object in of_library {
            let mut methods = Functions::new();
            described(object.methods.items(), "", of_library, &mut methods);
            types.insert(text(&object.name), methods);
        }
        functions_of(&*entry::<Entry>(ENTRY)(), "", &mut in_first_interface);
    }
    assert_same(&declared.functions, &functions, "");
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(types.keys().collect()),
        names(declared.types.keys().collect())
    );
    for (name, methods) in &declared.types {
        assert_same(methods, &types[name], &format!("{name}:"));
    }
    // The first interface, which has no place for the types of objects, has the same kinds.
    let kinds = functions.into_iter().map(|(name, (parameters, result))| {
        let parameters = parameters.iter().map(|value| value.kind).collect();
        (name, (parameters, result.kind))
    });
    assert_eq!(in_first_interface, kinds.collect());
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
