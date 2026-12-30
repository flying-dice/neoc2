//! The native module that `module-bindgen` has made of `orchard`, beside the bindings of the same crate.

#[path = "../generated/bindings.rs"]
mod bindings;
#[path = "native/waits.rs"]
mod waits;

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
use neoc_module::interface::{ENTRY, Entry, Module, flag, kind, v2};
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
    assert_eq!(
        lines,
        ["4", "5", "6", "8", "11", "13", "15", "17"],
        "{printed}"
    );
}

#[test]
fn a_script_cannot_tell_the_native_module_from_the_bindings() {
    run(include_str!("same.luau"));
}

/// Without a type checker, as most scripts run.
#[test]
fn a_number_is_no_text_where_rusts_caller_could_pass_either() {
    run(r#"
        local function refused(message, call, ...)
            local ok, error = pcall(call, ...)
            local said = string.gsub(tostring(error), "^.-:%d+: ", "")
            assert(not ok and said == message, said)
        end
        refused("larger: invalid argument #1 (string expected, got number)", native.larger, 10, 9)
        refused("smaller: invalid argument #1 (string expected, got number)", native.smaller, 10, 9)
        refused("larger: invalid argument #2 (string expected, got number)", native.larger, "10", 9)
        local larger = native.larger("b", "a")
        assert(typeof(larger) == "string" and larger == "b")

        -- The module has only the signature for numbers.
        refused("measure: invalid argument #1 (number expected, got string)", native.measure, "12")
        local measured = native.measure(12)
        assert(typeof(measured) == "number" and measured == 1)

        -- Rust takes only a text here, so a number is converted, as by Luau's own functions.
        local greeting = native.greeting(12)
        assert(typeof(greeting) == "string" and greeting == "Hello, 12!")
    "#);
}

#[test]
fn several_results_and_optional_integers_of_64_bits() {
    run(r#"
        local sum, overflowed = native.added(4294967295, 2)
        assert(typeof(sum) == "number" and sum == 1)
        assert(typeof(overflowed) == "boolean" and overflowed)

        local key, value = native.key_and_value("size=12")
        assert(typeof(key) == "string" and key == "size")
        assert(typeof(value) == "string" and value == "12")
        local missing = table.pack(native.key_and_value("pears"))
        assert(missing.n == 1 and missing[1] == nil)

        local doubled = native.doubled_u64(native.most_seeds() // 2)
        assert(typeof(doubled) == "u64" and tostring(doubled) == "18446744073709551614")
        local negative = native.doubled_i64(-3)
        assert(typeof(negative) == "i64" and tostring(negative) == "-6")
        local left_out = table.pack(native.doubled_u64())
        assert(left_out.n == 1 and left_out[1] == nil)
    "#);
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

/// The values of the parameters and of the result, as the second interface has them.
type InValues = (Vec<InLibrary>, InLibrary);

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

/// A value of the second interface, with the name of its type if it is an object.
#[derive(Debug)]
struct InLibrary {
    kind: u32,
    object: Option<String>,
}

/// # Safety
/// The value must be one of `types`' library, from [`entry`].
unsafe fn in_library(value: &v2::Value, types: &[v2::ObjectType]) -> InLibrary {
    let is_object = [
        kind::OBJECT,
        kind::OBJECT_TO_CHANGE,
        kind::OBJECT_TO_TAKE,
        kind::OPTIONAL_OBJECT,
    ]
    .contains(&value.kind);
    // SAFETY: as above.
    let object = is_object.then(|| unsafe { text(&types[value.object as usize].name) });
    InLibrary {
        kind: value.kind,
        object,
    }
}

/// The functions of a table of the second interface, or the methods of a type.
///
/// # Safety
/// The functions must come from `types`' library, from [`entry`].
unsafe fn described(
    functions: &[v2::Function],
    path: &str,
    types: &[v2::ObjectType],
    all: &mut Functions<InValues>,
) {
    // SAFETY: as above, so the lists are there forever.
    unsafe {
        for function in functions {
            let parameters = function.parameters.items().iter();
            let parameters = parameters.map(|one| in_library(one, types)).collect();
            let name = format!("{path}{}", text(&function.name));
            all.insert(name, (parameters, in_library(&function.result, types)));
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
    all: &mut Functions<InValues>,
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
    functions: Functions<Signatures>,
    types: BTreeMap<String, Functions<Signatures>>,
    /// What the loop over a value of each type gives, if it has one.
    loops: BTreeMap<String, String>,
}

/// What a list has between its commas, but for those between type parameters.
fn parts(list: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0;
    let parts = list.split(move |one| {
        depth += i32::from(one == '<') - i32::from(one == '>');
        one == ',' && depth == 0
    });
    parts.map(str::trim)
}

/// A function with several signatures has each in parentheses, with `&` between them.
fn signatures(of: &str) -> Signatures {
    let all: Vec<&str> = if of.starts_with("((") {
        let of = of.strip_prefix('(').and_then(|of| of.strip_suffix(')'));
        of.expect("it ends with a parenthesis")
            .split(") & (")
            .collect()
    } else {
        vec![of]
    };
    let all = all.iter().map(|signature| {
        let (parameters, result) = signature.split_once(" -> ").expect(of);
        let parameters = parameters.trim_start_matches('(').trim_end_matches(')');
        let parameters = parts(parameters).filter(|one| !one.is_empty());
        let types = parameters.map(|one| one.split_once(": ").map_or(one, |(_, of)| of));
        (types.map(str::to_owned).collect(), result.to_owned())
    });
    all.collect()
}

/// The lines of a table up to its end, which has one line for each function. A table that has a name of its own is in `named`.
fn declared_table<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    path: &str,
    named: &BTreeMap<&str, Functions<Signatures>>,
    all: &mut Functions<Signatures>,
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
            all.extend(inside.map(|(one, of)| (format!("{name}.{one}"), of.clone())));
        } else {
            all.insert(name, signatures(of));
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
            let end = of.find([' ', '<']).expect(line);
            let name = &of[..end];
            let mut methods = Functions::new();
            let brand = lines.next().expect(name);
            assert!(brand.starts_with("[\"@type\"]: "), "{brand}");
            let mut line = lines.next();
            // One for each type parameter.
            while line.is_some_and(|line| line.starts_with("[\"@")) {
                line = lines.next();
            }
            if let Some(field) = line.and_then(|line| line.strip_prefix("__iter: ")) {
                let entry = field.split_once(") -> () -> ").map(|(_, entry)| entry);
                let entry = entry.expect(field).trim_end_matches(',');
                declared.loops.insert(name.to_owned(), entry.to_owned());
                line = lines.next();
            }
            match line {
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

/// What Luau's types have for what the script chooses: the type parameters of `orchard`'s types, and `any` where nothing names one.
const CHOSEN: [&str; 4] = ["K", "V", "Q", "any"];

/// Whether Luau's types say this for a value of this kind.
fn says(luau: &str, of: &InLibrary) -> bool {
    if let Some(object) = &of.object {
        // Behind the name of a type are its type parameters.
        let luau = luau.strip_suffix('?').map_or_else(
            || luau.split('<').next().unwrap_or(luau).to_owned(),
            |one| format!("{}?", one.split('<').next().unwrap_or(one)),
        );
        // No two types of `orchard` have one name, so the file calls each by its own.
        return if of.kind == kind::OPTIONAL_OBJECT {
            luau.strip_suffix('?') == Some(object)
        } else {
            // A function in the table of a generic type takes its object as `any`.
            luau == *object || luau == "any"
        };
    }
    if let Some(values) = luau.strip_prefix('(').and_then(|of| of.strip_suffix(')'))
        && values.contains(", ")
    {
        return says_several(values, of.kind);
    }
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
        "u64?" | "(number | u64)?" => &[kind::OPTIONAL_U64],
        "i64?" | "(number | i64)?" => &[kind::OPTIONAL_I64],
        // What can be left out, and can be `nil`.
        "number?" | "boolean?" | "string?" | "{string}?" => &[kind::DATA],
        // An argument that the library compares is a `KEY`.
        chosen if CHOSEN.contains(&chosen) => &[kind::ITEM, kind::KEY],
        chosen
            if chosen
                .strip_suffix('?')
                .is_some_and(|of| CHOSEN.contains(&of)) =>
        {
            &[kind::OPTIONAL_ITEM]
        }
        _ => &[],
    };
    kinds.contains(&of.kind)
}

/// Whether Luau's types say this for several results. Of a pair that can be missing, each has a `?`.
fn says_several(values: &str, several: u32) -> bool {
    let values: Vec<_> = values.split(", ").collect();
    let are_missing = values.iter().all(|value| value.ends_with('?'));
    let items = kind::items_of(several);
    let items = items.into_iter().take_while(|&item| item != kind::NOTHING);
    let items: Vec<_> = items.collect();
    are_missing == (several & kind::ALL_CAN_BE_MISSING != 0)
        && values.len() == items.len()
        && values.iter().zip(items).all(|(value, kind)| {
            let without = value.strip_suffix('?').filter(|_| are_missing);
            says(without.unwrap_or(value), &InLibrary { kind, object: None })
        })
}

/// Whether this value is that of a place with these types, one for each signature. Where they differ, or one does not have
/// the place, it is plain data.
fn says_all(types: &[Option<&String>], of: &InLibrary) -> bool {
    match types {
        [Some(first), others @ ..] if others.iter().all(|other| *other == Some(*first)) => {
            says(first, of)
        }
        _ => of.kind == kind::DATA,
    }
}

/// The functions and methods that `orchard` has on some systems only, and not on this one.
fn absent() -> Vec<&'static str> {
    let of_some = [
        ("drive_of", cfg!(windows)),
        ("graft", cfg!(unix)),
        ("pond.frogs", cfg!(target_os = "linux")),
        ("Basket.lid", cfg!(windows)),
        ("Basket:lid", cfg!(windows)),
        ("Basket.shake", cfg!(unix)),
        ("Basket:shake", cfg!(unix)),
    ];
    let absent = of_some.into_iter().filter(|(_, is_here)| !is_here);
    absent.map(|(name, _)| name).collect()
}

/// Those with one signature whose arguments are exact: plain data, although Luau's types say what they are.
const EXACT: [&str; 3] = ["larger", "measure", "smaller"];

/// Both have the same functions, with the same types. `of` is what the names are in.
fn assert_same(declared: &Functions<Signatures>, in_library: &Functions<InValues>, of: &str) {
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(in_library.keys().collect()),
        names(declared.keys().collect()),
        "{of}"
    );
    for (name, signatures) in declared {
        let (values, result) = &in_library[name];
        let name = format!("{of}{name}");
        if absent().contains(&name.as_str()) {
            // It only says where it is. A method still takes its object.
            assert_eq!(result.kind, kind::NOTHING, "{name}");
            assert_eq!(values.len(), usize::from(of.ends_with(':')), "{name}");
            assert!(values.iter().all(|value| value.object.is_some()), "{name}");
            continue;
        }
        let most = signatures.iter().map(|(parameters, _)| parameters.len());
        assert_eq!(most.max(), Some(values.len()), "{name}");
        for (place, value) in values.iter().enumerate() {
            let types: Vec<_> = signatures
                .iter()
                .map(|(parameters, _)| parameters.get(place))
                .collect();
            let is_exact = EXACT.contains(&name.as_str()) && value.kind == kind::DATA;
            assert!(
                is_exact || says_all(&types, value),
                "{name} takes {types:?}, not {value:?}"
            );
        }
        let results: Vec<_> = signatures.iter().map(|(_, result)| Some(result)).collect();
        assert!(
            says_all(&results, result),
            "{name} gives {results:?}, not {result:?}"
        );
    }
}

/// `native.luau` has both signatures of `store`, and each system has one of them.
fn keep_signature_of_this_system(functions: &mut Functions<Signatures>) {
    let of_this_system = if cfg!(windows) { "string" } else { "number" };
    let store = functions.get_mut("store").expect("`orchard` has it");
    store.retain(|(parameters, _)| parameters[..] == [of_this_system]);
}

#[test]
fn the_library_has_the_functions_that_native_luau_declares() {
    let mut declared = declared();
    let mut functions = Functions::new();
    let mut types = BTreeMap::new();
    let mut loops = BTreeMap::new();
    let mut in_first_interface = Functions::new();
    // SAFETY: `export!` keeps the promises of the interface.
    unsafe {
        let library = &*entry::<v2::Entry>(v2::ENTRY)();
        let of_library = library.types.items();
        tables_of(&library.module, "", of_library, &mut functions);
        for object in of_library {
            // Scripts see neither the two methods of a loop nor the types of iterators.
            let (of_loop, methods): (Vec<&v2::Function>, Vec<&v2::Function>) = object
                .methods
                .items()
                .iter()
                .partition(|method| method.flags & (flag::STARTS_LOOP | flag::NEXT) != 0);
            if of_loop.iter().any(|method| method.flags == flag::NEXT) {
                assert!(methods.is_empty());
                continue;
            }
            if let Some(start) = of_loop.first() {
                let iterator = &of_library[start.result.object as usize];
                let [next] = iterator.methods.items() else {
                    panic!("an iterator has one method");
                };
                let entry = in_library(&next.result, of_library);
                loops.insert(text(&object.name), entry);
            }
            let mut described_methods = Functions::new();
            for method in methods {
                let one = std::slice::from_ref(method);
                described(one, "", of_library, &mut described_methods);
            }
            types.insert(text(&object.name), described_methods);
        }
        functions_of(&*entry::<Entry>(ENTRY)(), "", &mut in_first_interface);
    }
    assert_eq!(declared.functions["same"].len(), 2);
    keep_signature_of_this_system(&mut declared.functions);
    assert_same(&declared.functions, &functions, "");
    let names = |all: Vec<&String>| all.into_iter().cloned().collect::<Vec<_>>();
    assert_eq!(
        names(types.keys().collect()),
        names(declared.types.keys().collect())
    );
    for (name, methods) in &declared.types {
        assert_same(methods, &types[name], &format!("{name}:"));
    }
    assert_eq!(
        names(loops.keys().collect()),
        names(declared.loops.keys().collect())
    );
    assert!(!loops.is_empty());
    for (name, entry) in &loops {
        // Luau ends a loop at `nil`, so its type for the first value of an entry can be one.
        let declared = &declared.loops[name];
        let says_it = match declared
            .strip_prefix('(')
            .and_then(|of| of.strip_suffix(')'))
        {
            Some(values) => {
                let without = values.replacen("?,", ",", 1);
                without != values && says_several(&without, entry.kind)
            }
            None => declared
                .strip_suffix('?')
                .is_some_and(|one| says(one, entry)),
        };
        assert!(
            says_it,
            "a loop over {name} gives {declared}, not {entry:?}"
        );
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
