use std::{
    any::Any,
    ffi::c_void,
    io, mem,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use neoc_module::{
    Data, Object,
    interface::{
        self, Function, Library, List, Module, NamedData, ObjectType, Payload, Returned, Type, kind,
    },
};

use super::NativeModule;
use crate::{Files, Permission, Permissions, Vm};

/// Every file is this module, and none has a content.
struct Installed(&'static Library);

impl Files for Installed {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/shop").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, file: &Path) -> Option<PathBuf> {
        (file == Path::new("/shop/native.luau")).then(|| file.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == Path::new("/shop")
    }

    fn read(&self, _: &Path) -> io::Result<Vec<u8>> {
        unreachable!("the library takes the place of the file")
    }

    fn native_library(&self, file: &Path) -> Result<Option<PathBuf>, String> {
        Ok(Some(file.with_extension("so")))
    }

    fn load_native(&self, library: &Path) -> Result<NativeModule, String> {
        assert_eq!(library, Path::new("/shop/native.so"));
        // SAFETY: the tests make modules as the interface says.
        unsafe { NativeModule::new(self.0) }
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

fn run(library: &'static Library, script: &str) -> Result<(), String> {
    run_with(vec![Permission::All], library, script)
}

fn run_with(
    allowed: Vec<Permission>,
    library: &'static Library,
    script: &str,
) -> Result<(), String> {
    let mut vm = Vm::new()?;
    let permissions = Permissions {
        allowed,
        needed_for: |_| None,
        how_to_allow: |missing| format!("ask for {missing}"),
    };
    vm.add_require(Installed(library), &[], permissions)?;
    let script = format!("local native = require(\"./native\") {script}");
    vm.run(c"@main.luau", script.as_bytes())
}

/// A library with one function.
fn module_with(
    name: &'static [u8],
    parameters: &'static [u32],
    result: u32,
    call: interface::Call,
) -> &'static Library {
    let parameters: Vec<_> = parameters.iter().copied().map(Type::plain).collect();
    library_with(&[], name, keep(parameters), Type::plain(result), call)
}

fn library_with(
    types: &'static [ObjectType],
    name: &'static [u8],
    parameters: &'static [Type],
    result: Type,
    call: interface::Call,
) -> &'static Library {
    let functions = keep([Function {
        name: List::new(name),
        parameters: List::new(parameters),
        result,
        flags: 0,
        call,
    }]);
    library_of(types, functions)
}

fn library_of(types: &'static [ObjectType], functions: &'static [Function]) -> &'static Library {
    keep(Library {
        module: Module {
            name: List::new(b""),
            functions: List::new(functions),
            modules: List::new(&[]),
        },
        types: List::new(types),
    })
}

/// Keeps the value until the process ends. Valgrind would take one that nothing leads to for a mistake.
fn keep<T: Sync + 'static>(value: T) -> &'static T {
    static KEPT: Mutex<Vec<&(dyn Any + Sync)>> = Mutex::new(Vec::new());
    let value: &T = Box::leak(Box::new(value));
    KEPT.lock().unwrap().push(value);
    value
}

/// As [`keep`], for values that only one thread uses.
fn keep_all<T: 'static>(values: Vec<T>) -> &'static [T] {
    // Valgrind takes a number for the pointer that it is.
    static KEPT: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    let values = values.leak();
    KEPT.lock().unwrap().push(values.as_ptr().addr());
    values
}

unsafe extern "C" fn no_call(_: *const Payload, _: *mut Returned) {
    unreachable!("nothing calls this")
}

unsafe extern "C" fn no_drop(_: *mut c_void) {
    unreachable!("nothing makes an object")
}

#[test]
fn every_kind_of_value_gets_through() {
    static LIBRARY: OnceLock<&Library> = OnceLock::new();
    let library = LIBRARY.get_or_init(|| {
        neoc_module::Module::new()
            .function("f64", |value: f64| value)
            .function("bool", |value: bool| value)
            .function("bytes", |value: &[u8]| value.to_vec())
            .function("words", |text: &str| {
                text.split(' ').map(str::to_owned).collect::<Vec<_>>()
            })
            .function("lines", |text: &[u8]| {
                let lines = text.split(|byte| *byte == b'\n');
                lines.map(<[u8]>::to_vec).collect::<Vec<_>>()
            })
            .function("u8", |value: u8| value)
            .function("u16", |value: u16| value)
            .function("u32", |value: u32| value)
            .function("u64", |value: u64| value)
            .function("usize", |value: usize| value)
            .function("i8", |value: i8| value)
            .function("i16", |value: i16| value)
            .function("i32", |value: i32| value)
            .function("i64", |value: i64| value)
            .function("isize", |value: isize| value)
            .function("text", |value: &str| value.to_owned())
            .function("nothing", || ())
            .into_library()
    });
    run(
        library,
        r##"
        for name, values in {
            bool = { true, false },
            bytes = { "", "\xff\0" },
            f64 = { 0.5, -1e300, 1 / 0 },
            u8 = { 0, 255 },
            u16 = { 0, 65535 },
            u32 = { 0, 4294967295 },
            usize = { 0, 2 ^ 53 },
            i8 = { -128, 127 },
            i16 = { -32768, 32767 },
            i32 = { -2147483648, 2147483647 },
            isize = { -2 ^ 53, 2 ^ 53 },
            text = { "", "pears \0 plums é" },
        } do
            for _, value in values do
                assert(native[name](value) == value, name)
            end
        end
        assert(tostring(native.u64(2 ^ 63)) == "9223372036854775808")
        assert(tostring(native.i64(-2 ^ 63)) == "-9223372036854775808")
        assert(select("#", native.nothing()) == 0)
        assert(table.concat(native.words("pears and plums"), ",") == "pears,and,plums")
        assert(table.concat(native.lines("\xff\n\n\0"), ",") == "\xff,,\0")
        for name, values in { u8 = { -1, 256, 0.5 }, i8 = { -129, 128 }, u64 = { -1 }, text = { "\xff" }, bool = { 1 } } do
            for _, value in values do
                assert(not pcall(native[name], value), name)
            end
        end
        "##,
    )
    .unwrap();
}

#[test]
fn what_a_result_needed_is_given_back_once() {
    static FREED: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C" fn free(owner: *mut c_void) {
        assert_eq!(owner.addr(), 7);
        FREED.fetch_add(1, Ordering::Relaxed);
    }

    /// Takes the kind of what it returns.
    unsafe extern "C" fn give(arguments: *const Payload, result: *mut Returned) {
        let text = |text: &'static str| interface::Data {
            kind: kind::TEXT,
            payload: Payload {
                text: List::new(text.as_bytes()),
            },
        };
        let named = |name: &'static str, value| NamedData {
            name: List::new(name.as_bytes()),
            value,
        };
        let count = interface::Data {
            kind: kind::F64,
            payload: Payload { number: 2.0 },
        };
        let error = keep_all(vec![
            named("message", text("no pears")),
            named("count", count),
            named("code", text("sold_out")),
        ]);
        // SAFETY: called with one `u32` and room for a result.
        unsafe {
            let kind = (*arguments).unsigned as u32;
            let payload = match kind {
                kind::ERROR => Payload {
                    map: List::new(error),
                },
                _ => Payload {
                    text: List::new(b"pears"),
                },
            };
            result.write(Returned {
                kind,
                payload,
                free: Some(free),
                owner: ptr::without_provenance_mut(7),
            });
        }
    }

    let module = module_with(b"f", &[kind::U32], kind::TEXT, give);
    let cases = [
        (kind::TEXT, "assert(native.f(kind) == 'pears')"),
        (
            kind::ERROR,
            "local _, error = pcall(native.f, kind)
            assert(error.message == 'no pears' and error.code == 'sold_out' and error.count == 2)",
        ),
        (
            kind::PANIC,
            "assert(select(2, pcall(native.f, kind)) == 'f: pears')",
        ),
        (
            kind::F64,
            "assert(select(2, pcall(native.f, kind)):find('did not return what its module says'))",
        ),
    ];
    for (kind, script) in cases {
        FREED.store(0, Ordering::Relaxed);
        run(module, &format!("local kind = {kind}\n{script}")).unwrap();
        assert_eq!(FREED.load(Ordering::Relaxed), 1, "kind {kind}");
    }
}

#[test]
fn plain_data_gets_through() {
    static LIBRARY: OnceLock<&Library> = OnceLock::new();
    let library = LIBRARY.get_or_init(|| {
        neoc_module::Module::new()
            .function("same", |data: Data| data)
            .function("kind", |data: Data| {
                let kind = format!("{data:?}");
                kind.split('(').next().unwrap_or_default().to_owned()
            })
            .function("positive", |number: f64| (number > 0.0).then_some(number))
            .function("holes", || {
                Data::List(vec![1.0.into(), Data::Nothing, 3.0.into()])
            })
            .function("deep", |depth: u32| {
                (0..depth).fold(Data::Nothing, |data, _| Data::List(vec![data]))
            })
            .into_library()
    });
    run(
        library,
        r#"
        local function equal(a, b)
            if type(a) ~= "table" or type(b) ~= "table" then
                return a == b
            end
            for key, value in a do
                if not equal(value, b[key]) then return false end
            end
            for key in b do
                if a[key] == nil then return false end
            end
            return true
        end
        local backwards = {}
        for place = 9, 1, -1 do backwards[place] = place end
        for _, data in {
            5, true, false, "pears é", "\xff", {}, { 1, "two", { 3 } }, backwards,
            { name = "pears", options = { fresh = false, sizes = { 1.5 }, none = {} } },
        } do
            assert(equal(native.same(data), data))
        end
        assert(native.same() == nil and native.same(nil) == nil)
        assert(#native.same(backwards) == 9)
        assert(native.kind() == "Nothing" and native.kind({}) == "List" and native.kind({ a = 1 }) == "Map")
        assert(native.kind("é") == "Text" and native.kind("\xff") == "Bytes")
        assert(native.positive(2) == 2 and native.positive(-1) == nil)
        local holes = native.holes()
        assert(holes[1] == 1 and holes[2] == nil and holes[3] == 3)

        local function nested(depth)
            local data = nil
            for _ = 1, depth do data = { data } end
            return data
        end
        local function message(...)
            return select(2, pcall(...))
        end
        assert(native.same(nested(100)) and native.deep(100))
        -- Reading this one each time would take minutes.
        local large = table.create(1000000)
        local often = large
        for _ = 1, 11 do often = { often, often } end
        assert(#native.same(often) == 2)
        -- Each place of a table counts, however often it is there.
        local text = { string.rep("x", 100000) }
        assert(#native.same({ text, text })[2][1] == 100000)
        assert(message(native.same, table.create(11, text)):find("bytes of text", 1, true))
        assert(message(native.deep, 101):find("the native module made more than 100 tables in each other", 1, true))
        assert(message(native.deep, 1000000):find("more than 100 tables in each other", 1, true))
        local wide = {}
        for _ = 1, 99 do wide = { wide, wide } end
        local itself = {}
        itself[1] = itself
        for problem, data in {
            ["a value of the type function"] = print,
            ["a table that has both items and names"] = { 1, a = 2 },
            ["a list that has gaps, or does not start at 1"] = { [2] = 1 },
            ["a key that is neither a number nor a text"] = { [true] = 1 },
            ["a name that is not UTF-8"] = { ["\xff"] = 1 },
            ["more than 100 tables in each other"] = nested(101),
            ["more than 4096 values"] = wide,
            ["more than 1048576 bytes of text"] = table.create(1025, string.rep("x", 1024)),
        } do
            local expected = "invalid argument #1 to 'same' (plain data expected, without " .. problem .. ")"
            assert(message(native.same, data):find(expected, 1, true), message(native.same, data))
        end
        assert(message(native.same, itself):find("in each other", 1, true))
        "#,
    )
    .unwrap();
}

#[test]
fn a_result_can_point_into_an_argument_that_luau_does_not_keep() {
    /// The list of the items, and the items.
    type Kept = (interface::Data, Vec<interface::Data>);

    unsafe extern "C" fn free(kept: *mut c_void) {
        // SAFETY: `same_after_many` made it, and this is called once.
        drop(unsafe { Box::from_raw(kept.cast::<Kept>()) });
    }

    /// Luau makes so many tables before it gets the argument back that it collects garbage meanwhile.
    unsafe extern "C" fn same_after_many(arguments: *const Payload, result: *mut Returned) {
        let list = |items: &[interface::Data]| interface::Data {
            kind: kind::LIST,
            payload: Payload {
                list: List::new(items),
            },
        };
        let mut items: Vec<_> = (0..20_000).map(|_| list(&[])).collect();
        // SAFETY: there is one argument, and room for the result.
        unsafe {
            items.push((*arguments).data.read());
            let owner = Box::into_raw(Box::new((list(&items), items)));
            result.write(Returned {
                kind: kind::DATA,
                payload: Payload {
                    data: &raw const (*owner).0,
                },
                free: Some(free),
                owner: owner.cast(),
            });
        }
    }

    run(
        module_with(b"f", &[kind::DATA], kind::DATA, same_after_many),
        r#"
        local fruits = setmetatable({}, { __mode = "v" })
        for i = 1, 1000 do
            fruits["fruit" .. i] = { `pear {i}` }
        end
        local result = native.f(fruits)
        for name, fruit in result[#result] do
            assert(`pear {name:sub(6)}` == fruit[1], fruit[1])
        end
        "#,
    )
    .unwrap();
}

#[test]
fn a_flag_that_this_program_does_not_know_is_refused() {
    let functions = keep([Function {
        name: List::new(b"f"),
        parameters: List::new(&[]),
        result: Type::plain(kind::NOTHING),
        flags: 1,
        call: no_call,
    }]);
    let error = run(library_of(&[], functions), "").unwrap_err();
    assert!(
        error.contains("'f' needs a newer version of neoc"),
        "{error}"
    );

    let types = keep([ObjectType {
        name: List::new(b"Basket"),
        methods: List::new(&[]),
        flags: 1,
        drop: no_drop,
    }]);
    let error = run(library_of(types, &[]), "").unwrap_err();
    assert!(
        error.contains("'Basket' needs a newer version of neoc"),
        "{error}"
    );
}

#[test]
fn a_module_that_this_program_does_not_understand_is_refused() {
    let refused = |module| run(module, "").unwrap_err();

    let newer = "'f' needs a newer version of neoc";
    assert!(refused(module_with(b"f", &[99], kind::NOTHING, no_call)).contains(newer));
    assert!(refused(module_with(b"f", &[], 99, no_call)).contains(newer));
    // Only results can be nothing or a list, and only a call says that it failed.
    assert!(
        refused(module_with(
            b"f",
            &[kind::LIST_OF_TEXT],
            kind::NOTHING,
            no_call
        ))
        .contains(newer)
    );
    assert!(refused(module_with(b"f", &[kind::NOTHING], kind::NOTHING, no_call)).contains(newer));
    assert!(refused(module_with(b"f", &[], kind::ERROR, no_call)).contains(newer));

    let many = refused(module_with(b"f", &[kind::F64; 9], kind::NOTHING, no_call));
    assert!(many.contains("'f' takes more than 8 arguments"), "{many}");
}

#[test]
fn an_object_that_this_program_does_not_understand_is_refused() {
    fn basket(methods: List<Function>) -> &'static [ObjectType; 1] {
        keep([ObjectType {
            name: List::new(b"Basket"),
            methods,
            flags: 0,
            drop: no_drop,
        }])
    }

    let refused = |library, message: &str| {
        let error = run(library, "").unwrap_err();
        assert!(error.contains(message), "{error}");
    };
    let newer = "'f' needs a newer version of neoc";
    let nothing = || Type::plain(kind::NOTHING);
    let object = |kind, of: &'static ObjectType| Type { kind, object: of };

    let types = basket(List::new(&[]));
    let of_no_type = keep([Type::plain(kind::OBJECT_TO_READ)]);
    refused(
        library_with(types, b"f", of_no_type, nothing(), no_call),
        newer,
    );
    let of_another_library = keep([object(kind::OBJECT, &basket(List::new(&[]))[0])]);
    refused(
        library_with(types, b"f", of_another_library, nothing(), no_call),
        newer,
    );
    // A result cannot be borrowed.
    for kind in [kind::OBJECT_TO_READ, kind::OBJECT_TO_CHANGE] {
        refused(
            library_with(types, b"f", &[], object(kind, &types[0]), no_call),
            newer,
        );
    }

    let methods = keep([Function {
        name: List::new(b"put"),
        parameters: List::new(keep([Type::plain(99)])),
        result: nothing(),
        flags: 0,
        call: no_call,
    }]);
    let library = library_with(basket(List::new(methods)), b"f", &[], nothing(), no_call);
    refused(library, "'put' needs a newer version of neoc");
}

/// Counts how many there are.
struct Basket(Vec<String>);

static BASKETS: AtomicU32 = AtomicU32::new(0);

impl Drop for Basket {
    fn drop(&mut self) {
        BASKETS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn baskets() -> &'static Library {
    static LIBRARY: OnceLock<&Library> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let basket = || {
            BASKETS.fetch_add(1, Ordering::Relaxed);
            Object::new(Basket(Vec::new()))
        };
        let methods = neoc_module::Module::new()
            .function("put", |basket: &mut Basket, fruit: &str| {
                basket.0.push(fruit.to_owned());
            })
            .function("count", |basket: &Basket| basket.0.len())
            .function("same_count", |one: &Basket, other: &Basket| {
                one.0.len() == other.0.len()
            })
            .function("pour", |from: &mut Basket, to: &mut Basket| {
                to.0.append(&mut from.0)
            })
            .function("empty", |basket: Object<Basket>| {
                mem::take(&mut basket.into_inner().0)
            })
            .function("pack", |basket: Object<Basket>, _tag: u8| basket)
            .function("break", |_: &mut Basket| -> () { panic!("a hole") });
        neoc_module::Module::new()
            .function("basket", basket)
            .function("price", || Object::new(5_u8))
            .object::<Basket>("Basket", methods)
            .object::<u8>("Price", neoc_module::Module::new())
            .into_library()
    })
}

#[test]
fn scripts_hold_objects_of_a_native_module() {
    run(
        baskets(),
        r#"
        local function fails(message, f, ...)
            local ok, error = pcall(f, ...)
            assert(not ok and tostring(error):find(message, 1, true), tostring(error))
        end

        local basket, other = native.basket(), native.basket()
        assert(typeof(basket) == "Basket")
        basket:put("pear")
        basket:put("plum")
        assert(basket:count() == 2 and other:count() == 0)
        assert(basket:same_count(basket))

        fails("this call uses the Basket already", basket.pour, basket, basket)
        fails("Basket expected, got Price", basket.count, native.price())
        fails("Basket expected, got string", basket.count, "pear")
        fails("Basket expected, got userdata", basket.count, newproxy())
        fails("missing argument", basket.count)
        fails("a hole", basket["break"], basket)
        assert(basket:count() == 2)
        assert(getmetatable(basket) == nil or not pcall(setmetatable, basket, {}))
        assert(not pcall(function() basket.count = nil end))

        basket:pour(other)
        assert(other:count() == 2)

        -- A wrong argument after the object leaves the object where it is.
        fails("number", basket.pack, basket, "tag")
        local packed = basket:pack(1)
        fails("the Basket is gone, 'pack' took it", basket.count, basket)
        assert(packed:count() == 0)
        assert(table.concat(other:empty(), ",") == "pear,plum")
        fails("the Basket is gone, 'empty' took it", other.empty, other)

        for _ = 1, 1000 do
            native.basket()
        end
        "#,
    )
    .unwrap();
    // Closing the VM drops the rest.
    assert_eq!(BASKETS.load(Ordering::Relaxed), 0);
}

#[test]
fn modules_are_only_so_deep_in_each_other() {
    let nested = |depth| {
        let innermost = neoc_module::Module::new().function("f", || 3);
        let module = (1..depth).fold(innermost, |module, _| {
            neoc_module::Module::new().module("inner", module)
        });
        module.into_library()
    };
    let script = "for _ = 2, 100 do native = native.inner end assert(native.f() == 3)";
    run(nested(100), script).unwrap();
    let error = run(nested(101), "").unwrap_err();
    assert!(
        error.contains("it has more than 100 modules in each other"),
        "{error}"
    );
}

#[test]
fn a_name_that_is_no_text_is_refused() {
    for name in [&b"\xff"[..], b"a\0b"] {
        let module = module_with(name, &[], kind::NOTHING, no_call);
        let error = run(module, "").unwrap_err();
        assert!(
            error.contains("a name in it is not UTF-8 or has a zero byte"),
            "{error}"
        );
    }
}

#[test]
fn a_library_without_a_module_is_refused() {
    // SAFETY: null is what this must refuse.
    let result = unsafe { NativeModule::new(ptr::null()) };
    assert_eq!(result.err().unwrap(), "it could not make its module");
}

#[test]
fn a_script_that_is_not_allowed_everything_loads_no_library() {
    // Loading it would find a module that is refused for another reason.
    let module = module_with(b"f", &[99], kind::NOTHING, no_call);
    let allowed = Permission::EVERY.into_iter();
    let allowed = allowed.filter(|permission| *permission != Permission::All);
    let error = run_with(allowed.collect(), module, "").unwrap_err();
    assert_eq!(
        error,
        "main.luau:1: could not load the native module of '/shop/native.luau': it needs a permission. ask for all"
    );
}
