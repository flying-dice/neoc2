//! `require` with files that are only in memory. `neoc-cli` tests it with those on the disk.

use std::{
    cell::Cell,
    ffi::{CStr, CString, c_int},
    io,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use luau_sys::{
    LUA_OK, LUA_TFUNCTION, LUA_TSTRING, lua_State, lua_close, lua_cpcall, lua_settop,
    lua_touserdata, lua_type,
};

use super::configuration;
use crate::{
    Error, Files, Limits, Module, Object, ObjectType, Offer, Permission, Permissions, Refused, Vm,
    limits::Limiter,
    tests::{ALLOCATIONS_LEFT, memory_limit, time_limit},
    vm::load_source,
};

/// Files that are only in memory, of which each has its path and content.
struct Memory(Vec<(PathBuf, String)>);

impl Memory {
    fn new(files: &[(&str, &str)]) -> Self {
        let files = files.iter();
        Self(
            files
                .map(|(path, content)| (path.into(), (*content).to_owned()))
                .collect(),
        )
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.0.iter().map(|(path, _)| path)
    }
}

impl Files for Memory {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/home/shop").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.strip_prefix("/home/shop").unwrap_or(file).to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        self.paths().find(|file| *file == path).cloned()
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.paths()
            .any(|file| file != path && file.starts_with(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let file = self.0.iter().find(|(file, _)| *file == path);
        match file.ok_or(io::ErrorKind::NotFound)?.1.as_str() {
            "unreadable" => Err(io::ErrorKind::PermissionDenied.into()),
            content => Ok(content.into()),
        }
    }

    fn alias(&self, name: &str, _: &Path) -> Option<PathBuf> {
        match name {
            "top" => Some("/".into()),
            "gone" => Some("/gone".into()),
            "cut" => Some("/home/shop/fruit\0/pears".into()),
            "stand" => Some("/stand/".into()),
            "above" => Some("/home/../stand/pears".into()),
            "drive" => Some(r"C:\shop\D:pears".into()),
            _ => None,
        }
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let packages = Path::new("/home/shop/packages");
        let is_package = |folder: &&Path| folder.parent() == Some(packages);
        file.ancestors().find(is_package).map(Path::to_owned)
    }
}

fn nothing_allowed() -> Permissions {
    allowed(&[])
}

/// Only the functions of `@rust/disk` need a permission.
fn allowed(permissions: &[Permission]) -> Permissions {
    use Permission::{Read, Write};
    Permissions {
        allowed: permissions.to_vec(),
        needed_for: |function| match function {
            ["@rust/disk", "read"] | ["@rust/disk", "File", "read"] => Some(&[Read]),
            ["@rust/disk", "files", "copy"] => Some(&[Read, Write]),
            ["@rust/disk", ..] => None,
            _ => Some(&[]),
        },
        how_to_allow: |missing| format!("Ask for {missing}."),
    }
}

/// The numbers are a module inside `@rust/shop`.
const SHOP: Module = Module {
    name: c"@rust/shop",
    functions: Vec::new,
    methods_of: None,
    modules: || {
        vec![Module {
            name: c"numbers",
            functions: || vec![Offer::new(c"double", |number: f64| number * 2.0)],
            methods_of: None,
            modules: Vec::new,
            refused: Vec::new,
        }]
    },
    refused: || {
        vec![
            Refused {
                reason: "it is unsafe",
                names: "peek poke",
            },
            Refused {
                reason: "it gives `bool`",
                names: "is_open",
            },
        ]
    },
};

#[test]
fn a_script_loads_a_file_that_loads_a_rust_module() {
    let files = Memory::new(&[
        ("/home/.luaurc", r#"{ "aliases": { "stock": "/stock" } }"#),
        // On the way up it does not matter that `/home/shop` is a folder too.
        ("/home/shop.luau", "return {}"),
        ("/home/shop/apples.luau", "return 3"),
        (
            "/stock/pears.luau",
            "return require('@rust/shop').numbers.double(4)",
        ),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[SHOP], nothing_allowed()).unwrap();
    let source = b"assert(require('@stock/pears') == 8)";
    vm.run(c"@main.luau", source).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_limit_holds_in_a_module_and_names_its_line() {
    let files = Memory::new(&[("/home/shop/endless.luau", "end_time()\nwhile true do end")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.register(c"end_time", |state| {
        // SAFETY: the script that calls this has a limit for its time.
        unsafe { state.end_time() };
        state.return_nothing()
    })
    .unwrap();
    vm.limit(time_limit(Duration::from_secs(3600)));
    let error = vm
        .run(
            c"@main.luau",
            b"while true do pcall(require, './endless') end",
        )
        .unwrap_err();
    assert_eq!(
        error,
        "endless.luau:2: the script takes longer than its limit of 3600s"
    );
    vm.limit(Limits::default());
    vm.run(c"@main.luau", b"").unwrap();
}

#[test]
fn a_memory_limit_names_the_line_in_the_module() {
    let files = Memory::new(&[(
        "/home/shop/shelf.luau",
        "local all = {}\nwhile true do table.insert(all, buffer.create(1000)) end",
    )]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.limit(memory_limit(4 << 20));
    let error = vm.run(c"@main.luau", b"require('./shelf')").unwrap_err();
    assert_eq!(
        error,
        "shelf.luau:2: the script needs more memory than its limit of 4 MiB"
    );
}

#[test]
fn what_a_stopped_script_put_in_a_module_is_gone() {
    let files = Memory::new(&[("/home/shop/shelf.luau", "return {}")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.limit(memory_limit(16 << 20));
    for (ending, must_stop) in [
        ("while true do put(100000) end", true),
        ("for _ = 1, 140 do put(100000) end", false),
    ] {
        let source = format!(
            "local shelf = require('./shelf')
            local function put(size) table.insert(shelf, buffer.create(size)) end
            {ending}"
        );
        let ended = vm.run(c"@main.luau", source.as_bytes());
        assert_eq!(ended.is_err(), must_stop, "{ended:?}");
        vm.run(c"@main.luau", b"local large = buffer.create(12e6)")
            .unwrap();
    }
}

/// The root has no name, so `init.luau` in it is a file like any other.
#[test]
fn a_file_in_the_root_can_be_named_init() {
    let files = Memory::new(&[("/init.luau", "return 3")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(require('./init') == 3 and require('@top/init') == 3)";
    vm.run(c"@/main.luau", source).unwrap();
}

/// Luau's library would take `/home/shop/fruit`, and look for other files from there.
#[test]
fn a_file_whose_path_has_a_zero_byte_is_an_error() {
    let files = Memory::new(&[("/home/shop/fruit\0/pears.luau", "return 3")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(not pcall(require, '@cut'))";
    vm.run(c"@main.luau", source).unwrap();
}

/// Taking a name away from `/home/../stand` or `C:\shop\D:pears` does not lead to the folder around it.
#[test]
fn a_path_of_the_host_with_more_than_names_is_an_error() {
    let mut files = vec![
        ("/stand/pears.luau", "return 3"),
        ("/home/../stand/pears.luau", "return 3"),
    ];
    // Elsewhere this is a name like any other.
    if cfg!(windows) {
        files.extend([
            (r"C:\shop\D:pears.luau", "return 3"),
            ("D:pears.luau", "return 3"),
        ]);
    }
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&files), &[], nothing_allowed())
        .unwrap();
    let source = b"assert(not pcall(require, '@above') and not pcall(require, '@drive'))";
    vm.run(c"@/main.luau", source).unwrap();
    // The script itself is found nowhere.
    let source = b"assert(not pcall(require, './stand/pears'))";
    vm.run(c"@/home/../main.luau", source).unwrap();
}

/// `/stand/.lua` is a file in the folder, and not the folder with a suffix.
#[test]
fn an_alias_can_end_with_a_separator() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "same": "/stand/" } }"#,
        ),
        ("/stand/init.luau", "return 3"),
        ("/stand/.lua", "return 4"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(require('@stand') == 3 and require('@same') == 3)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_script_can_catch_the_error_of_a_file_and_go_on() {
    let files = Memory::new(&[
        ("/home/shop/failing.luau", "error('no data')"),
        ("/home/shop/invalid.luau", "local = 1"),
        ("/home/shop/pears.luau", "return 3"),
        ("/home/shop/unreadable.luau", "unreadable"),
        ("/home/shop/yielding.luau", "coroutine.yield()"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"for name, expected in {
            failing = 'no data', invalid = 'Expected identifier', missing = 'could not resolve',
            unreadable = 'could not read', yielding = 'can not yield',
        } do
            local loaded, problem = pcall(require, './' .. name)
            assert(not loaded and string.find(problem, expected), problem)
        end
        assert(require('./pears') == 3)";
    vm.run(c"@main.luau", source).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_script_cannot_change_a_rust_module() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP], nothing_allowed())
        .unwrap();
    let source = b"local shop = require('@rust/shop')
        assert(not pcall(function() shop.numbers = nil end))
        assert(not pcall(function() shop.numbers.double = nil end))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_name_that_scripts_cannot_have_says_why() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP], nothing_allowed())
        .unwrap();
    for (name, reason) in [
        ("peek", "it is unsafe"),
        ("poke", "it is unsafe"),
        ("is_open", "it gives `bool`"),
    ] {
        let source = format!("local shop = require('@rust/shop')\nshop.{name}()");
        let error = vm.run(c"@main.luau", source.as_bytes()).unwrap_err();
        assert_eq!(
            error,
            format!("main.luau:2: {name} is not available: {reason}")
        );
    }
}

#[test]
fn a_host_can_change_a_module() {
    const CHANGES: Module = Module {
        name: c"@rust/shop",
        functions: || vec![Offer::new(c"peek", || "nothing".to_owned())],
        methods_of: None,
        modules: || {
            vec![Module {
                name: c"numbers",
                functions: || vec![Offer::new(c"half", |number: f64| number / 2.0)],
                methods_of: None,
                modules: Vec::new,
                refused: || {
                    vec![Refused {
                        reason: "this shop is small",
                        names: "double",
                    }]
                },
            }]
        },
        refused: || {
            vec![Refused {
                reason: "the host says so",
                names: "is_open",
            }]
        },
    };
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP, CHANGES], nothing_allowed())
        .unwrap();
    let source = b"local shop = require('@rust/shop')
        local function why(from, name)
            local _, message = pcall(function() return from[name] end)
            return string.match(message, ': (.*)')
        end
        assert(shop.peek() == 'nothing' and shop.numbers.half(4) == 2)
        assert(why(shop, 'is_open') == 'is_open is not available: the host says so')
        assert(why(shop, 'poke') == 'poke is not available: it is unsafe')
        assert(why(shop.numbers, 'double') == 'double is not available: this shop is small')";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_later_function_or_module_takes_the_place_of_the_other() {
    const FUNCTION: Module = Module {
        name: c"@rust/shop",
        functions: || vec![Offer::new(c"numbers", || 4.0)],
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    };
    for (modules, expected) in [
        (&[SHOP, FUNCTION], "shop.numbers() == 4"),
        (&[FUNCTION, SHOP], "shop.numbers.double(2) == 4"),
    ] {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Memory::new(&[]), modules, nothing_allowed())
            .unwrap();
        let source = format!("local shop = require('@rust/shop')\nassert({expected})");
        vm.run(c"@main.luau", source.as_bytes()).unwrap();
    }
}

#[test]
fn too_many_modules_that_refuse_names_are_an_error() {
    static MODULES: [Module; 256] = [SHOP; 256];
    for (modules, works) in [(&MODULES[..255], true), (&MODULES[..], false)] {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Memory::new(&[]), modules, nothing_allowed())
            .unwrap();
        let loaded = vm.run(c"@main.luau", b"require('@rust/shop')");
        assert_eq!(loaded.is_ok(), works);
    }
}

#[test]
fn only_the_names_that_are_refused_are_errors() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP], nothing_allowed())
        .unwrap();
    let source = b"local shop = require('@rust/shop')
        for _, other in { '', ' ', 'pee', 'peek poke', 'weigh', 1, true, {} } do
            assert(shop[other] == nil)
        end
        assert(shop.numbers.peek == nil)
        for name in shop do assert(name == 'numbers') end
        local metatable = getmetatable(shop)
        assert(metatable.__index() == nil and metatable.__index(nil, 4) == nil)
        assert(not pcall(metatable.__index, nil, 'peek'))
        assert(not pcall(function() metatable.__index = nil end))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn only_a_script_from_a_file_can_require() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[("/home/shop/pears.luau", "return 3")]),
        &[],
        nothing_allowed(),
    )
    .unwrap();
    vm.run(c"@main.luau", b"require('./pears')").unwrap();
    let error = vm.run(c"=stdin", b"require('./pears')").unwrap_err();
    assert!(error.contains("not supported"), "{error}");
}

#[test]
fn each_script_gets_modules_of_its_own() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[("/home/shop/pears.luau", "return {}")]),
        &[],
        nothing_allowed(),
    )
    .unwrap();
    let source = b"local pears = require('./pears')
        assert(pears.count == nil)
        pears.count = 3
        assert(require('./pears').count == 3)";
    vm.run(c"@first.luau", source).unwrap();
    vm.run(c"@second.luau", source).unwrap();
}

/// On a disk, a folder around the script could have a configuration with this alias.
#[test]
fn an_alias_that_no_configuration_has_is_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[], nothing_allowed())
        .unwrap();
    let error = vm.run(c"@main.luau", b"require('@fruit')").unwrap_err();
    assert!(error.contains("@fruit is not a valid alias"), "{error}");
}

#[test]
fn a_path_that_is_not_utf_8_is_not_another_one() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[
            ("/home/shop/\u{fffd}.luau", "return 3"),
            ("/home/shop/\u{10000}.luau", "return 4"),
        ]),
        &[],
        nothing_allowed(),
    )
    .unwrap();
    let source = br"assert(require('./\u{fffd}') == 3)
        assert(not pcall(require, './\xff'))
        assert(require('./\u{10000}') == 4)
        -- The same letter as its two halves in UTF-16.
        assert(not pcall(require, './\xed\xa0\x80\xed\xb0\x80'))";
    vm.run(c"@main.luau", source).unwrap();
}

/// The same files, but with paths that start at no root.
struct Relative(Memory);

impl Files for Relative {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(name.to_owned())
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        self.0.real_path(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.0.is_directory(path)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        self.0.read(file)
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

#[test]
fn a_file_is_never_taken_for_a_rust_module() {
    const MODULES: &[Module] = &[Module {
        name: c"@rust/shop",
        functions: Vec::new,
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }];
    let files = Relative(Memory::new(&[
        ("@rust/shop.luau", "return 'a file'"),
        ("@rust/main.luau", "return require('./shop')"),
        ("pears.luau", "return 3"),
    ]));
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, MODULES, nothing_allowed()).unwrap();
    let source = b"assert(type(require('@rust/shop')) == 'table')
        assert(require('./@rust/main') == 'a file')
        assert(require('./pears') == 3)
        assert(not pcall(require, '../pears'))
        assert(not pcall(require, '@rust/../pears'))";
    vm.run(c"@main.luau", source).unwrap();
}

/// Loads `pears.luau` by an alias in this `.config.luau`.
fn run_with_configuration(configuration: &str) -> Result<(), Error> {
    let files = Memory::new(&[
        ("/home/shop/.config.luau", configuration),
        ("/home/shop/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.run(c"@main.luau", b"assert(require('@fruit') == 3)")
}

#[test]
fn a_text_with_a_zero_byte_in_a_configuration_is_an_error() {
    let configuration = r"return { luau = { aliases = { fruit = './pears\0x' } } }";
    let error = run_with_configuration(configuration).unwrap_err();
    assert!(error.contains("zero byte"), "{error}");
}

#[test]
fn a_configuration_can_have_100_tables_inside_each_other() {
    for innermost in ["{}", "{ 5 }"] {
        let run = |tables: usize| {
            run_with_configuration(&format!(
                "local inner = {innermost}
                for _ = 3, {tables} do inner = {{ inner }} end
                return {{ luau = {{ aliases = {{ fruit = './pears' }} }}, inner = inner }}"
            ))
        };
        run(100).unwrap();
        let error = run(101).unwrap_err();
        assert!(
            error.contains("more than 100 tables"),
            "{innermost}: {error}"
        );
    }
}

#[test]
fn a_configuration_runs_as_luau_says_and_never_ends_the_process() {
    run_with_configuration(
        "export type Fruit = string
        local shared = coroutine.wrap(function(): { [string]: Fruit } return { fruit = './pears' } end)()
        return { luau = { aliases = shared }, again = shared } -- the end",
    )
    .unwrap();
    for (configuration, problem) in [
        (
            "local fruit = {} fruit.fruit = fruit return fruit",
            "more than 100 tables inside each other",
        ),
        ("return {}, {}", "exactly one value"),
        ("\nlocal = 1", ":2: Expected identifier"),
        ("return {} end)()) --", "Expected <eof>"),
        ("\nerror('sold out')", ":2: sold out"),
        ("error({})", "must be a text"),
        ("error()", "must be a text"),
        ("error(5)", "5"),
        (
            // The large text is there so that the limit comes long before the time is up, also under valgrind.
            "local fruit = { string.rep('pears', 10_000) }
            for _ = 1, 50 do fruit = { fruit, fruit } end return fruit",
            "larger than 10000000 bytes",
        ),
        (
            "return table.create(1000, string.rep('pears', 10_000))",
            "larger than 10000000 bytes",
        ),
        ("coroutine.yield()", "cannot yield"),
        (
            "coroutine.wrap(function() while true do end end)()",
            "timed out",
        ),
    ] {
        let error = run_with_configuration(configuration).unwrap_err();
        assert!(error.contains(problem), "{configuration}: {error}");
    }
}

/// The library makes the VM of a configuration itself, so this cannot refuse it memory from a script.
#[test]
fn a_configuration_without_memory_is_an_error() {
    struct Attempt {
        allocations: u32,
        type_left_to_run: c_int,
    }

    unsafe extern "C-unwind" fn prepare(l: *mut lua_State) -> c_int {
        // SAFETY: called with an attempt by `lua_cpcall`, which is a protected call.
        unsafe {
            let attempt = &mut *lua_touserdata(l, 1).cast::<Attempt>();
            lua_settop(l, 0);
            assert!(load_source(l, c"=config", b"return {}"));
            ALLOCATIONS_LEFT.set(Some(attempt.allocations));
            configuration::prepare(l);
            ALLOCATIONS_LEFT.set(None);
            attempt.type_left_to_run = lua_type(l, -1);
        }
        0
    }

    const ATTEMPTS: u32 = 50;
    let mut refused = 0;
    for allocations in 0..ATTEMPTS {
        let mut attempt = Attempt {
            allocations,
            type_left_to_run: LUA_TSTRING,
        };
        let limiter = Limiter::new();
        // SAFETY: nobody else has the new state, and it is closed before the limiter goes.
        let status = unsafe {
            let l = limiter.new_state();
            assert!(!l.is_null());
            let status = lua_cpcall(l, Some(prepare), (&raw mut attempt).cast());
            // An error skips the line that does this in `prepare`.
            ALLOCATIONS_LEFT.set(None);
            lua_close(l);
            status
        };
        // Running a text instead of a function is an error.
        if status != LUA_OK || attempt.type_left_to_run == LUA_TSTRING {
            refused += 1;
        } else {
            assert_eq!(attempt.type_left_to_run, LUA_TFUNCTION);
        }
    }
    assert!((1..ATTEMPTS).contains(&refused), "{refused}");
}

#[test]
fn an_alias_to_a_whole_file_is_that_file() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": {
                "pears": "/shop/pears.lua",
                "plums": "/shop/plums",
                "settings": "/shop/.config.luau",
                "json": "/shop/.config.json",
                "lua": "/shop/.config.lua"
            } }"#,
        ),
        ("/shop/pears.lua", "return require('./apples')"),
        ("/shop/pears.luau", "return 'another file'"),
        ("/shop/apples.luau", "return 5"),
        ("/shop/plums", "not a script"),
        ("/shop/.config.luau", "return {}"),
        ("/shop/.config.luau.luau", "return 'another file'"),
        ("/shop/.config.lua", "return 11"),
        ("/shop/.config.json", "not a script"),
        ("/shop/.config.json.luau", "return 9"),
        ("/shop/plums.luau", "return 7"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.run(
        c"@main.luau",
        b"assert(require('@pears') == 5)
        assert(require('@plums') == 7)
        assert(not pcall(require, '@settings'))
        assert(require('@json') == 9)
        assert(require('@lua') == 11)",
    )
    .unwrap();
}

#[test]
fn a_vm_gets_require_once() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[], nothing_allowed())
        .unwrap();
    assert!(
        vm.add_require(Memory::new(&[]), &[], nothing_allowed())
            .is_err()
    );
}

#[test]
fn a_script_in_the_root_of_a_disk_can_require() {
    let mut vm = Vm::new().unwrap();
    let files = Memory::new(&[
        ("/pears.luau", "return 3"),
        ("/.luaurc", r#"{ "aliases": { "fruit": "./pears" } }"#),
    ]);
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.run(
        c"@/main.luau",
        b"assert(require('./pears') == 3 and require('@fruit') == 3)",
    )
    .unwrap();
}

/// Without its suffix, the first is the folder itself, and the second the one around it.
#[test]
fn a_file_can_have_a_name_of_dots() {
    for script in ["..luau", "...luau"] {
        let path = format!("/home/shop/{script}");
        let aliases = format!(r#"{{ "aliases": {{ "dots": "{path}" }} }}"#);
        let files = Memory::new(&[
            (&path, "return require('./pears')"),
            ("/home/shop/.luaurc", &aliases),
            ("/home/shop/pears.luau", "return 'mine'"),
            ("/home/pears.luau", "return 'of another folder'"),
            ("/pears.luau", "return 'of another folder'"),
        ]);
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[], nothing_allowed()).unwrap();
        let name = CString::new(format!("@{script}")).unwrap();
        let source = b"assert(require('./pears') == 'mine' and require('@dots') == 'mine')";
        vm.run(&name, source).unwrap();
    }
}

/// There is no folder for it to be the module of.
#[test]
fn an_init_file_in_the_root_of_a_disk_can_require() {
    let mut vm = Vm::new().unwrap();
    let files = Memory::new(&[("/pears.luau", "return 3"), ("/init.luau", "return 5")]);
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    vm.run(
        c"@/init.luau",
        b"assert(require('./pears') == 3)
        assert(not pcall(require, '@top'))",
    )
    .unwrap();
}

#[test]
fn a_relative_alias_can_lead_up_but_not_above_the_root() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "up": "..", "above": "shop/../../../.." } }"#,
        ),
        ("/home/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(require('@up/pears') == 3)
        assert(not pcall(require, '@above/home/pears'))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_folder_with_both_kinds_of_configuration_is_an_error() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "fruit": "./pears" } }"#,
        ),
        (
            "/home/shop/.config.luau",
            "return { luau = { aliases = { fruit = './pears' } } }",
        ),
        ("/home/shop/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let error = vm.run(c"@main.luau", b"require('@fruit')").unwrap_err();
    assert!(error.contains("ambiguous configuration file"), "{error}");
}

#[test]
fn a_configuration_further_out_than_the_host_allows_is_not_found() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "figs": "./figs" } }"#,
        ),
        ("/home/shop/figs.luau", "return 3"),
        (
            "/home/shop/packages/pears/.luaurc",
            r#"{ "aliases": { "plums": "../plums/plums" } }"#,
        ),
        (
            "/home/shop/packages/pears/src/init.luau",
            "assert(require('@plums') == 5)
            assert(require('@top/home/shop/figs') == 3)
            assert(require('../../figs') == 3)
            return require('@figs')",
        ),
        ("/home/shop/packages/plums/plums.luau", "return 5"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(require('@figs') == 3)
        require('./packages/pears/src')";
    let error = vm.run(c"@main.luau", source).unwrap_err();
    assert!(error.contains("@figs is not a valid alias"), "{error}");
}

#[test]
fn an_alias_of_the_host_can_be_the_root_of_a_disk() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[("/shop/pears.luau", "return 3")]),
        &[],
        nothing_allowed(),
    )
    .unwrap();
    vm.run(c"@main.luau", b"assert(require('@top/shop/pears') == 3)")
        .unwrap();
}

#[test]
fn an_alias_can_name_one_of_the_host() {
    let files = Memory::new(&[
        ("/home/shop/yellow.luau", "return 7"),
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "home": "@Top/home", "gone": "./yellow" } }"#,
        ),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    // The host has a path for `@gone`, but nothing is there.
    let source = b"assert(require('@home/shop/yellow') == 7)
        assert(require('@gone') == 7)";
    vm.run(c"@main.luau", source).unwrap();
}

fn in_lower_case(path: &Path) -> PathBuf {
    path.as_os_str().to_ascii_lowercase().into()
}

/// A disk where `PEARS` and `pears` are the same name, as on Windows and most Macs.
struct AnyCase(Memory);

impl Files for AnyCase {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.0.locate(name)
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.0.name(file)
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        let mut files = self.0.paths();
        files
            .find(|file| in_lower_case(file) == in_lower_case(path))
            .cloned()
    }

    fn is_directory(&self, path: &Path) -> bool {
        let mut folders = self.0.paths().flat_map(|file| file.ancestors().skip(1));
        folders.any(|folder| in_lower_case(folder) == in_lower_case(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.read(path)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.0.alias(name, from)
    }
}

#[test]
fn the_file_of_a_folder_can_be_in_upper_and_lower_case() {
    let files = [
        (
            "/home/shop/fruit/Init.LUAU",
            "return require('./apples') + require('@self/pears')",
        ),
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "whole": "/home/shop/fruit/INIT.LUAU" } }"#,
        ),
        ("/home/shop/fruit/pears.luau", "return 3"),
        ("/home/shop/fruit/.Config.luau", "return {}"),
        ("/home/shop/apples.luau", "return 5"),
    ];
    let mut vm = Vm::new().unwrap();
    vm.add_require(AnyCase(Memory::new(&files)), &[], nothing_allowed())
        .unwrap();
    let source = b"assert(require('./fruit') == 8 and require('./Fruit') == 8)
        assert(require('@whole') == 8)
        for _, name in { 'init', 'INIT', '.config', '.CONFIG' } do
            assert(not pcall(require, './fruit/' .. name))
        end";
    vm.run(c"@main.luau", source).unwrap();

    // Elsewhere this is a name like any other.
    let files = [
        ("/home/shop/INIT.luau", "return require('./init/pears')"),
        ("/home/shop/init/pears.luau", "return 3"),
    ];
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&files), &[], nothing_allowed())
        .unwrap();
    vm.run(c"@main.luau", b"assert(require('./INIT') == 3)")
        .unwrap();
}

#[test]
fn a_script_without_a_suffix_is_not_the_file_of_its_folder() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[("/home/shop/pears.luau", "return 3")]),
        &[],
        nothing_allowed(),
    )
    .unwrap();
    vm.run(c"@init", b"assert(require('./pears') == 3)")
        .unwrap();
}

/// Each file loads the next one, up to a last one that is nested as deeply as Luau allows.
struct Chain;

impl Chain {
    const FILES: usize = 190;

    fn place(path: &Path) -> Option<usize> {
        let name = path.strip_prefix("/home").ok()?.to_str()?;
        let place = name.strip_suffix(".luau")?.parse().ok();
        place.filter(|place| *place < Self::FILES)
    }
}

impl Files for Chain {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        Some(Path::new("/home").join(name))
    }

    fn name(&self, file: &Path) -> PathBuf {
        file.to_owned()
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        Self::place(path).map(|_| path.to_owned())
    }

    fn is_directory(&self, path: &Path) -> bool {
        path == "/home"
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let next = Self::place(path).unwrap() + 1;
        Ok(if next < Self::FILES {
            format!("return require('./{next}')").into()
        } else {
            "local function f() ".repeat(2000).into()
        })
    }

    fn alias(&self, _: &str, _: &Path) -> Option<PathBuf> {
        None
    }
}

#[test]
fn deep_source_at_the_end_of_many_files_fits_the_stack() {
    let run = || {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Chain, &[], nothing_allowed()).unwrap();
        vm.run(c"@main.luau", b"require('./0')").unwrap_err()
    };
    let thread = thread::Builder::new().stack_size(Vm::STACK_SIZE);
    let error = thread.spawn(run).unwrap().join().unwrap();
    let last = Chain::FILES - 1;
    assert!(error.contains(&format!("{last}.luau:1:")), "{error}");
}

#[test]
fn a_configuration_is_no_module_but_its_name_can_be_a_folder() {
    let files = Memory::new(&[
        ("/home/shop/.config/pears.luau", "return 3"),
        ("/home/shop/.config.luau", "return {}"),
        ("/home/.config.luau", "return {}"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(require('./.config/pears') == 3)
        assert(not pcall(require, '@top/home/.config'))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_path_with_a_zero_byte_is_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(
        Memory::new(&[("/home/shop/pears.luau", "return 3")]),
        &[],
        nothing_allowed(),
    )
    .unwrap();
    let error = vm
        .run(c"@main.luau", br"require('./pears\0x')")
        .unwrap_err();
    assert!(error.contains("zero byte"), "{error}");
}

/// Luau's library calls itself for each of them, so without a limit they fill the stack.
#[test]
fn too_many_aliases_that_name_each_other_are_an_error() {
    let vm_with_aliases = |count: usize| {
        let aliases = (1..count).map(|n| format!(r#""a{}": "@a{n}","#, n - 1));
        let aliases: String = aliases.collect();
        let configuration = format!(
            r#"{{ "aliases": {{ {aliases} "a{}": "/shop" }} }}"#,
            count - 1
        );
        let files = Memory::new(&[
            ("/home/shop/.luaurc", &configuration),
            ("/shop/pears.luau", "return 3"),
        ]);
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[], nothing_allowed()).unwrap();
        vm
    };
    let source = b"assert(require('@a0/pears') == 3)";
    let mut vm = vm_with_aliases(100);
    // Each `require` counts from the start.
    for _ in 0..2 {
        vm.run(c"@main.luau", source).unwrap();
    }
    // The configuration is also longer than the buffer that Luau's library tries first.
    let mut vm = vm_with_aliases(15_000);
    for _ in 0..2 {
        let error = vm.run(c"@main.luau", source).unwrap_err();
        assert!(error.contains("too many aliases"), "{error}");
    }
}

#[test]
fn an_alias_can_be_the_root_of_a_disk_or_a_folder_with_a_suffix() {
    let files = Memory::new(&[
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "root": "/", "folder": "/shop.lua" } }"#,
        ),
        ("/shop/pears.luau", "return 3"),
        ("/shop.lua/pears.luau", "return 5"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], nothing_allowed()).unwrap();
    let source = b"assert(require('@root/shop/pears') == 3)
        assert(require('@folder/pears') == 5)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_module_brings_the_types_of_its_integers() {
    const MODULES: &[Module] = &[Module {
        name: c"@rust/numbers",
        functions: || vec![Offer::new(c"largest", || u64::MAX)],
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }];
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), MODULES, nothing_allowed())
        .unwrap();
    let source = b"local largest = require('@rust/numbers').largest()
        assert(typeof(largest) == 'u64' and largest - 1 < largest)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn the_functions_for_a_type_are_the_methods_of_its_objects() {
    struct Pear {
        weight: f64,
    }

    const PEARS: Module = Module {
        name: c"@rust/pears",
        functions: || vec![Offer::new(c"same", |pear: Object<Pear>| pear)],
        methods_of: None,
        modules: || {
            vec![Module {
                name: c"Pear",
                functions: || {
                    vec![
                        Offer::new(c"new", |weight: f64| Object::new(Pear { weight })),
                        Offer::new(c"weigh", |pear: &Pear| pear.weight),
                        Offer::new(c"grow", |pear: &mut Pear, by: f64| pear.weight += by),
                    ]
                },
                methods_of: Some(ObjectType::of::<Pear>()),
                modules: Vec::new,
                refused: || {
                    vec![Refused {
                        reason: "it is unsafe",
                        names: "peel",
                    }]
                },
            }]
        },
        refused: Vec::new,
    };
    let mut vm = Vm::new().unwrap();
    // An object can be there before its methods are.
    vm.offer(c"found", || Object::new(Pear { weight: 1.0 }))
        .unwrap();
    vm.add_require(Memory::new(&[]), &[PEARS], nothing_allowed())
        .unwrap();
    let source = b"local early = found()
        assert(typeof(early) == 'Pear')
        -- A run before this one had them.
        assert(not pcall(function() early:weigh() end))
        local pears = require('@rust/pears')
        local pear = pears.Pear.new(3)
        pear:grow(2)
        assert(pear:weigh() == 5 and pears.Pear.weigh(pear) == 5 and early:weigh() == 1)
        assert(pear.pip == nil)
        local _, message = pcall(function() pear:peel() end)
        assert(string.find(message, 'peel is not available: it is unsafe'), message)
        local _, message = pcall(pears.Pear.weigh, 3)
        assert(string.find(message, 'Pear expected, got number'), message)
        assert(pears.same(pear):weigh() == 5)
        local _, message = pcall(function() pear:weigh() end)
        assert(string.find(message, \"the Pear is gone, 'same' took it\"), message)";
    // Each run loads its modules again.
    for _ in 0..2 {
        vm.run(c"@main.luau", source).unwrap();
    }
}

#[test]
fn a_module_that_cannot_be_loaded_leaves_the_methods_as_they_are() {
    struct Pear;
    const fn pear(functions: fn() -> Vec<Offer>) -> Module {
        Module {
            name: c"Pear",
            functions,
            methods_of: Some(ObjectType::of::<Pear>()),
            modules: Vec::new,
            refused: Vec::new,
        }
    }
    const fn pears(name: &'static CStr, modules: fn() -> Vec<Module>) -> Module {
        Module {
            name,
            functions: Vec::new,
            methods_of: None,
            modules,
            refused: Vec::new,
        }
    }
    const GOOD: Module = pears(c"@rust/good", || {
        vec![pear(|| vec![Offer::new(c"weigh", |_: &Pear| 1.0)])]
    });
    // What it refuses is only found to be too much after the modules inside.
    const BAD: Module = Module {
        refused: || {
            vec![Refused {
                reason: "it is unsafe",
                names: "peel",
            }]
        },
        ..pears(c"@rust/bad", || {
            vec![pear(|| vec![Offer::new(c"weigh", |_: &Pear| 2.0)])]
        })
    };
    static MODULES: [Module; 258] = {
        let mut modules = [BAD; 258];
        modules[0] = GOOD;
        modules
    };

    let mut vm = Vm::new().unwrap();
    vm.offer(c"found", || Object::new(Pear)).unwrap();
    vm.add_require(Memory::new(&[]), &MODULES, nothing_allowed())
        .unwrap();
    let source = b"require('@rust/good')
        local _, message = pcall(function() require('@rust/bad') end)
        assert(string.find(message, 'too many modules'), message)
        assert(found():weigh() == 1)";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_module_that_runs_out_of_memory_leaves_the_methods_as_they_are() {
    struct Pear;
    struct Pip;
    thread_local! {
        static OTHERS: Cell<u32> = const { Cell::new(0) };
        static REFUSED: Cell<bool> = const { Cell::new(false) };
    }
    const fn module(
        name: &'static CStr,
        functions: fn() -> Vec<Offer>,
        methods_of: ObjectType,
        modules: fn() -> Vec<Module>,
    ) -> Module {
        Module {
            name,
            functions,
            methods_of: Some(methods_of),
            modules,
            refused: Vec::new,
        }
    }
    const ONE: Module = module(
        c"@rust/one",
        || vec![Offer::new(c"weigh", |_: &Pear| 1.0)],
        ObjectType::of::<Pear>(),
        Vec::new,
    );
    const OTHER: Module = module(
        c"@rust/other",
        || vec![Offer::new(c"weigh", |_: &Pear| 2.0)],
        ObjectType::of::<Pear>(),
        || {
            let functions = || vec![Offer::new(c"count", |_: &Pip| 3.0)];
            vec![module(c"Pip", functions, ObjectType::of::<Pip>(), Vec::new)]
        },
    );
    let source = b"require('@rust/one')
        local others = {}
        for n = 1, others_before() do others[n] = { { n }, function() return n end, { [others] = n } } end
        refuse_one()
        local ok = pcall(function() require('@rust/other') end)
        refuse_no_more()
        if ok then
            assert(pear():weigh() == 2 and pip():count() == 3)
        else
            was_refused()
            assert(pear():weigh() == 1)
            assert(not pcall(function() pip():count() end))
        end";

    let mut refused = 0;
    // Luau asks for memory for many small values at once, so other ones must have it ask at each place.
    for others in 0..500 {
        OTHERS.set(others);
        let mut vm = Vm::without_native_code().unwrap();
        vm.offer(c"pear", || Object::new(Pear)).unwrap();
        vm.offer(c"pip", || Object::new(Pip)).unwrap();
        vm.offer(c"others_before", || OTHERS.get()).unwrap();
        vm.offer(c"refuse_one", || ALLOCATIONS_LEFT.set(Some(0)))
            .unwrap();
        vm.offer(c"refuse_no_more", || ALLOCATIONS_LEFT.set(None))
            .unwrap();
        vm.offer(c"was_refused", || REFUSED.set(true)).unwrap();
        vm.add_require(Memory::new(&[]), &[ONE, OTHER], nothing_allowed())
            .unwrap();
        vm.run(c"@main.luau", source).unwrap();
        refused += u32::from(REFUSED.replace(false));
    }
    assert!(refused > 5, "{refused}");
}

#[test]
fn a_module_that_has_itself_inside_is_an_error() {
    fn endless() -> Vec<Module> {
        vec![Module {
            name: c"again",
            functions: Vec::new,
            methods_of: None,
            modules: endless,
            refused: Vec::new,
        }]
    }
    const MODULES: &[Module] = &[Module {
        name: c"@rust/mirror",
        functions: Vec::new,
        methods_of: None,
        modules: endless,
        refused: Vec::new,
    }];
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), MODULES, nothing_allowed())
        .unwrap();
    let error = vm.run(c"@main.luau", b"require('@rust/mirror')");
    let error = error.unwrap_err();
    assert!(
        error.contains("too many modules inside each other"),
        "{error}"
    );
}

const DISK: &[Module] = &[Module {
    name: c"@rust/disk",
    functions: || {
        vec![
            Offer::new(c"read", || 3.0),
            Offer::new(c"unknown", || 3.0),
            Offer::new(c"files.copy", || 3.0),
            Offer::new(c"\xff", || 3.0),
        ]
    },
    methods_of: None,
    modules: || {
        vec![Module {
            name: c"files",
            functions: || vec![Offer::new(c"copy", || 3.0)],
            methods_of: None,
            modules: Vec::new,
            refused: Vec::new,
        }]
    },
    refused: Vec::new,
}];

/// Runs the source as `main.luau`, next to a module `helper`.
fn run_with_disk(permissions: &[Permission], source: &str) -> Result<(), Error> {
    let helper =
        "local disk = require('@rust/disk')\nreturn { read = function() return (disk.read()) end }";
    let files = Memory::new(&[("/home/shop/helper.luau", helper)]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, DISK, allowed(permissions)).unwrap();
    vm.run(c"@main.luau", source.as_bytes())
}

#[test]
fn a_function_works_only_with_all_the_permissions_that_it_needs() {
    use Permission::*;
    let is_allowed = |permissions: &[Permission], name| {
        let source = format!("assert(require('@rust/disk').{name}() == 3)");
        run_with_disk(permissions, &source).is_ok()
    };
    assert!(is_allowed(&[Read], "read"));
    assert!(!is_allowed(&[], "read"));
    assert!(!is_allowed(
        &[Write, Network, Environment, Programs],
        "read"
    ));
    assert!(is_allowed(&[Write, Read], "files.copy"));
    assert!(!is_allowed(&[Read], "files.copy"));
    // Nobody said what this one needs.
    assert!(!is_allowed(
        &[Read, Write, Network, Environment, Programs],
        "unknown"
    ));
    // Neither for a name that only looks like the way to another function, or that is not UTF-8.
    for name in ["files.copy", r"\xff"] {
        let source = format!("assert(require('@rust/disk')['{name}']() == 3)");
        assert!(run_with_disk(&[Read, Write], &source).is_err());
        run_with_disk(&[All], &source).unwrap();
    }
    for name in ["read", "files.copy", "unknown"] {
        assert!(is_allowed(&[All], name));
    }
}

#[test]
fn a_method_needs_the_permissions_of_its_function() {
    struct File;
    const FILES: &[Module] = &[Module {
        name: c"@rust/disk",
        functions: Vec::new,
        methods_of: None,
        modules: || {
            vec![Module {
                name: c"File",
                functions: || vec![Offer::new(c"read", |_: &File| 3.0)],
                methods_of: Some(ObjectType::of::<File>()),
                modules: Vec::new,
                refused: Vec::new,
            }]
        },
        refused: Vec::new,
    }];
    let run = |permissions: &[Permission]| {
        let mut vm = Vm::new().unwrap();
        vm.offer(c"file", || Object::new(File)).unwrap();
        vm.add_require(Memory::new(&[]), FILES, allowed(permissions))
            .unwrap();
        vm.run(
            c"@main.luau",
            b"require('@rust/disk')\nassert(file():read() == 3)",
        )
    };
    run(&[Permission::Read]).unwrap();
    assert_eq!(
        run(&[Permission::Write]).unwrap_err(),
        "main.luau:2: 'read' needs a permission. Ask for read."
    );
}

#[test]
fn a_refusal_names_the_function_the_missing_permissions_and_the_place() {
    let source = "local disk = require('@rust/disk')\ndisk.files.copy()";
    assert_eq!(
        run_with_disk(&[], source).unwrap_err(),
        "main.luau:2: 'copy' needs a permission. Ask for read,write."
    );
    assert_eq!(
        run_with_disk(&[Permission::Write], source).unwrap_err(),
        "main.luau:2: 'copy' needs a permission. Ask for read."
    );
}

#[test]
fn a_refusal_in_a_module_names_the_line_of_the_script_too() {
    let source = "local helper = require('./helper')\nlocal number = helper.read()";
    assert_eq!(
        run_with_disk(&[], source).unwrap_err(),
        "helper.luau:2: 'read' needs a permission. Ask for read.\n  called from main.luau:2"
    );
}

#[test]
fn a_script_can_catch_a_refusal() {
    let source = "assert(not pcall(require('@rust/disk').read))";
    run_with_disk(&[], source).unwrap();
}

#[test]
fn a_permission_is_read_by_its_name() {
    for permission in Permission::EVERY {
        assert_eq!(permission.name().parse(), Ok(permission));
    }
    assert!("Read".parse::<Permission>().is_err());
    assert!("".parse::<Permission>().is_err());
}
