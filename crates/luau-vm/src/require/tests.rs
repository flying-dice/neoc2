//! `require` with files that are only in memory. `neoc-cli` tests it with those on the disk.

use std::{
    cell::{Cell, RefCell},
    ffi::{CString, c_int},
    io,
    path::{Path, PathBuf},
    rc::Rc,
    thread,
    time::Duration,
};

use luau_sys::{
    LUA_OK, LUA_TFUNCTION, LUA_TSTRING, lua_State, lua_close, lua_cpcall, lua_settop,
    lua_touserdata, lua_type,
};

use super::configuration;
use crate::{
    Error, Everything, Files, Limits, Module, Object, ObjectType, Offer, Permissions, Refused,
    StopHandle, Vm,
    limits::Limiter,
    luau_functions,
    tests::{ALLOCATIONS_LEFT, memory_limit, time_limit},
    vm::load_source,
    vm_functions,
};

/// Files that are only in memory, of which each has its path and content. And whether it has bare packages.
struct Memory(Vec<(PathBuf, String)>, bool);

impl Memory {
    fn new(files: &[(&str, &str)]) -> Self {
        let files = files.iter();
        Self(
            files
                .map(|(path, content)| (path.into(), (*content).to_owned()))
                .collect(),
            false,
        )
    }

    fn with_bare_packages(mut self, has_bare_packages: bool) -> Self {
        self.1 = has_bare_packages;
        self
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

    fn module_to_allow(&self, file: &Path) -> Option<String> {
        (file == "/home/shop/secret.luau").then(|| "secret".to_owned())
    }

    fn has_bare_packages(&self) -> bool {
        self.1
    }

    fn outermost_configuration_folder(&self, file: &Path) -> Option<PathBuf> {
        let packages = Path::new("/home/shop/packages");
        let is_package = |folder: &&Path| folder.parent() == Some(packages);
        file.ancestors().find(is_package).map(Path::to_owned)
    }
}

#[derive(Clone, Default)]
struct Host {
    /// Allowed from the start.
    allows: &'static [&'static str],
    /// Those that get a yes when it is asked.
    would_allow: &'static [&'static str],
    questions: Rc<RefCell<Vec<String>>>,
}

impl Permissions for Host {
    fn is_allowed(&self, module: &str, _: Option<&str>) -> bool {
        self.allows.contains(&module)
    }

    fn ask(&self, module: &str, _: Option<&str>, place: &str) -> Result<(), String> {
        let question = format!("{module} at {place}");
        self.questions.borrow_mut().push(question);
        let would_allow = self.would_allow.contains(&module);
        would_allow.then_some(()).ok_or(format!("no {module}"))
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
    vm.add_require(files, &[SHOP], Everything).unwrap();
    let source = b"assert(require('@stock/pears') == 8)";
    vm.run(c"@main.luau", source).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_limit_holds_in_a_module_and_names_its_line() {
    let files = Memory::new(&[("/home/shop/endless.luau", "end_time()\nwhile true do end")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], Everything).unwrap();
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
        "./endless.luau:2: the script takes longer than its limit of 3600s"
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
    vm.add_require(files, &[], Everything).unwrap();
    vm.limit(memory_limit(4 << 20));
    let error = vm.run(c"@main.luau", b"require('./shelf')").unwrap_err();
    assert_eq!(
        error,
        "./shelf.luau:2: the script needs more memory than its limit of 4 MiB"
    );
}

#[test]
fn what_a_stopped_script_put_in_a_module_is_gone() {
    let files = Memory::new(&[("/home/shop/shelf.luau", "return {}")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], Everything).unwrap();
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

/// Also what only Rust can release, also while the VM stays open.
#[test]
fn what_a_module_held_is_dropped_after_a_stop() {
    thread_local! {
        static DROPPED: Cell<usize> = const { Cell::new(0) };
        static HANDLE: Cell<Option<StopHandle>> = const { Cell::new(None) };
    }
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            DROPPED.set(DROPPED.get() + 1);
        }
    }
    fn open() -> Vm {
        let files = Memory::new(&[("/home/shop/shelf.luau", "return {}")]);
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, &[], Everything).unwrap();
        vm.offer(c"held", || Object::new(Held)).unwrap();
        vm
    }
    let source = b"table.insert(require('./shelf'), held()) stop() while true do end";

    let mut stopped = open();
    HANDLE.set(Some(stopped.stop_handle()));
    stopped
        .offer(c"stop", || HANDLE.take().unwrap().stop())
        .unwrap();
    let mut late = open();
    late.limit(time_limit(Duration::from_secs(60)));
    late.register(c"stop", |state| {
        // SAFETY: a script with a limit of the time calls this.
        unsafe { state.end_time() };
        state.return_nothing()
    })
    .unwrap();

    for (dropped, vm) in [&mut stopped, &mut late].into_iter().enumerate() {
        vm.run(c"@main.luau", source).unwrap_err();
        assert_eq!(DROPPED.get(), dropped + 1);
    }
}

/// The root has no name, so `init.luau` in it is a file like any other.
#[test]
fn a_file_in_the_root_can_be_named_init() {
    let files = Memory::new(&[("/init.luau", "return 3")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], Everything).unwrap();
    let source = b"assert(require('./init') == 3 and require('@top/init') == 3)";
    vm.run(c"@/main.luau", source).unwrap();
}

/// Luau's library would take `/home/shop/fruit`, and look for other files from there.
#[test]
fn a_file_whose_path_has_a_zero_byte_is_an_error() {
    let files = Memory::new(&[("/home/shop/fruit\0/pears.luau", "return 3")]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(Memory::new(&files), &[], Everything)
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(Memory::new(&[]), &[SHOP], Everything)
        .unwrap();
    let source = b"local shop = require('@rust/shop')
        assert(not pcall(function() shop.numbers = nil end))
        assert(not pcall(function() shop.numbers.double = nil end))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn a_name_that_scripts_cannot_have_says_why() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP], Everything)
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
    vm.add_require(Memory::new(&[]), &[SHOP, CHANGES], Everything)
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
fn the_reason_of_the_last_module_counts_whatever_is_allowed() {
    const LATER: Module = Module {
        name: c"@rust/shop",
        functions: Vec::new,
        methods_of: None,
        modules: Vec::new,
        refused: || {
            vec![Refused {
                reason: "the host says so",
                names: "poke",
            }]
        },
    };
    for allows in [&["@rust/shop/numbers"][..], &[]] {
        let host = Host {
            allows,
            ..Host::default()
        };
        let mut vm = Vm::new().unwrap();
        vm.add_require(Memory::new(&[]), &[SHOP, LATER], host)
            .unwrap();
        let error = vm.run(c"@main.luau", b"print(require('@rust/shop').poke)");
        let expected = "main.luau:1: poke is not available: the host says so";
        assert_eq!(error.unwrap_err(), expected);
    }
}

#[test]
fn a_module_comes_before_a_function_with_the_same_name_in_its_layer() {
    const BOTH: Module = Module {
        functions: || vec![Offer::new(c"numbers", || 4.0)],
        ..SHOP
    };
    const MORE: Module = Module {
        modules: || {
            vec![Module {
                name: c"numbers",
                functions: || vec![Offer::new(c"half", |number: f64| number / 2.0)],
                methods_of: None,
                modules: Vec::new,
                refused: Vec::new,
            }]
        },
        ..BOTH
    };
    const MODULES: &[Module] = &[BOTH, MORE];
    let host = Host {
        allows: &["@rust/shop"],
        ..Host::default()
    };
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), MODULES, Everything)
        .unwrap();
    let source = b"local numbers = require('@rust/shop').numbers
        assert(numbers.half(4) == 2 and numbers.double(4) == 8)";
    vm.run(c"@main.luau", source).unwrap();
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), MODULES, host.clone())
        .unwrap();
    let error = vm.run(c"@main.luau", b"print(require('@rust/shop').numbers)");
    assert_eq!(error.unwrap_err(), "main.luau:1: no @rust/shop/numbers");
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
        vm.add_require(Memory::new(&[]), modules, Everything)
            .unwrap();
        let source = format!("local shop = require('@rust/shop')\nassert({expected})");
        vm.run(c"@main.luau", source.as_bytes()).unwrap();
    }
}

/// Otherwise the host could not tell it from another one with such a name.
#[test]
fn a_module_whose_name_is_not_utf_8_is_an_error() {
    const ODD: Module = Module {
        name: c"@rust/odd",
        functions: Vec::new,
        methods_of: None,
        modules: || {
            vec![Module {
                name: c"\xff",
                functions: Vec::new,
                methods_of: None,
                modules: Vec::new,
                refused: Vec::new,
            }]
        },
        refused: Vec::new,
    };
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[ODD], Everything)
        .unwrap();
    let error = vm.run(c"@main.luau", b"require('@rust/odd')").unwrap_err();
    assert!(error.contains("not UTF-8"), "{error}");
}

#[test]
fn any_number_of_modules_can_refuse_names() {
    static MODULES: [Module; 300] = {
        let mut modules = [SHOP; 300];
        modules[0].refused = || {
            vec![Refused {
                reason: "it is the first",
                names: "first",
            }]
        };
        modules
    };
    for allows in [&["@rust/shop/numbers"][..], &[]] {
        let host = Host {
            allows,
            ..Host::default()
        };
        let mut vm = Vm::new().unwrap();
        vm.add_require(Memory::new(&[]), &MODULES, host).unwrap();
        let source = b"local shop = require('@rust/shop')
            local _, message = pcall(function() return shop.first end)
            assert(shop.weigh == nil and string.find(message, 'it is the first'), message)";
        vm.run(c"@main.luau", source).unwrap();
    }
}

#[test]
fn only_the_names_that_are_refused_are_errors() {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), &[SHOP], Everything)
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
        Everything,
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
        Everything,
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
    vm.add_require(Memory::new(&[]), &[], Everything).unwrap();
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
        Everything,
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
        Some(if name == Path::new("astray") {
            "/home/../stand/pears.luau".into()
        } else {
            name.strip_prefix(".").unwrap_or(name).to_owned()
        })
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
    vm.add_require(files, MODULES, Everything).unwrap();
    let source = b"assert(type(require('@rust/shop')) == 'table')
        assert(require('./@rust/main') == 'a file')
        assert(require('./pears') == 3)
        assert(not pcall(require, '../pears'))
        assert(not pcall(require, '@rust/../pears'))";
    vm.run(c"@main.luau", source).unwrap();
}

#[test]
fn modules_resolve_with_paths_that_start_at_no_root() {
    let files = Relative(Memory::new(&[
        (".luaurc", r#"{ "aliases": { "box": "./shop" } }"#),
        ("main.luau", ""),
        ("shop/main.luau", ""),
        ("shop/pears.luau", ""),
        ("shop/fruit/init.luau", ""),
    ]));
    let source = b"local resolve = require('@test/luau').resolveModule
        for path, file in {
            ['./pears'] = 'shop/pears.luau', ['./fruit'] = 'shop/fruit/init.luau', ['../main'] = 'main.luau', ['@box/pears'] = 'shop/pears.luau',
        } do
            assert(resolve(path, '@shop/main.luau') == file, path)
        end
        assert(resolve('./shop/pears', '@main.luau') == 'shop/pears.luau')
        assert(not pcall(resolve, '../../main', '@shop/main.luau'))
        assert(resolve('./pears', '@shop/fruit/../main.luau') == 'shop/pears.luau')
        assert(not pcall(resolve, '@self', '@../shop/main.luau'))";
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, LUAU, Everything).unwrap();
    vm.run(c"@main.luau", source).unwrap();
}

/// A path that starts at no root has no `/` in front of its first name.
#[test]
fn the_folder_where_relative_paths_start_can_be_a_module() {
    let resolve = |files: &[(&'static str, &'static str)], expected: &str| {
        let mut vm = Vm::new().unwrap();
        vm.add_require(Relative(Memory::new(files)), LUAU, Everything)
            .unwrap();
        let source = format!(
            "assert(require('@test/luau').resolveModule('./', '@main.luau') == '{expected}')"
        );
        vm.run(c"@main.luau", source.as_bytes()).unwrap();
    };
    resolve(
        &[("main.luau", ""), ("init.luau", ""), ("/init.luau", "")],
        "init.luau",
    );
    resolve(&[("main.luau", ""), ("/init.luau", "")], "");
}

/// A host must not give such a path, see [`Files::locate`].
#[test]
fn a_path_of_the_host_with_a_parent_in_it_resolves_to_nothing() {
    let files = Relative(Memory::new(&[("/stand/pears.luau", "")]));
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, LUAU, Everything).unwrap();
    let source = b"local resolve = require('@test/luau').resolveModule
        assert(resolve('@self', '@/stand/pears.luau') == '/stand/pears.luau')
        assert(not pcall(resolve, '@self', '@astray'))";
    vm.run(c"@main.luau", source).unwrap();
}

const LUAU: &[Module] = &[Module {
    name: c"@test/luau",
    functions: crate::luau_functions,
    methods_of: None,
    modules: Vec::new,
    refused: Vec::new,
}];

/// Loads `pears.luau` by an alias in this `.config.luau`.
fn run_with_configuration(configuration: &str) -> Result<(), Error> {
    let files = Memory::new(&[
        ("/home/shop/.config.luau", configuration),
        ("/home/shop/pears.luau", "return 3"),
    ]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[], Everything).unwrap();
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
            "local pears = string.rep('x', 6e7) return pears .. pears",
            "not enough memory",
        ),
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(Memory::new(&[]), &[], Everything).unwrap();
    assert!(vm.add_require(Memory::new(&[]), &[], Everything).is_err());
}

#[test]
fn a_script_in_the_root_of_a_disk_can_require() {
    let mut vm = Vm::new().unwrap();
    let files = Memory::new(&[
        ("/pears.luau", "return 3"),
        ("/.luaurc", r#"{ "aliases": { "fruit": "./pears" } }"#),
    ]);
    vm.add_require(files, &[], Everything).unwrap();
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
        vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(files, &[], Everything).unwrap();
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
        Everything,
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(AnyCase(Memory::new(&files)), &[], Everything)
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
    vm.add_require(Memory::new(&files), &[], Everything)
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
        Everything,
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
        vm.add_require(Chain, &[], Everything).unwrap();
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
    vm.add_require(files, &[], Everything).unwrap();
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
        Everything,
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
            ("/home/shop/main.luau", ""),
            ("/shop/pears.luau", "return 3"),
        ]);
        let mut vm = Vm::new().unwrap();
        vm.add_require(files, LUAU, Everything).unwrap();
        vm
    };
    let resolve = b"assert(require('@test/luau').resolveModule('@a0/pears', '@main.luau') == '/shop/pears.luau')";
    let source = b"assert(require('@a0/pears') == 3)";
    let mut vm = vm_with_aliases(100);
    // Each `require` counts from the start.
    for _ in 0..2 {
        vm.run(c"@main.luau", source).unwrap();
    }
    // Lute follows more.
    let mut vm = vm_with_aliases(1000);
    for _ in 0..2 {
        vm.run(c"@main.luau", resolve).unwrap();
        assert!(vm.run(c"@main.luau", source).is_err());
    }
    // The configuration is also longer than the buffer that Luau's library tries first.
    let mut vm = vm_with_aliases(15_000);
    for _ in 0..2 {
        for source in [&source[..], resolve] {
            let error = vm.run(c"@main.luau", source).unwrap_err();
            assert!(error.contains("too many aliases"), "{error}");
        }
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
    vm.add_require(files, &[], Everything).unwrap();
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
    vm.add_require(Memory::new(&[]), MODULES, Everything)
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
    vm.add_require(Memory::new(&[]), &[PEARS], Everything)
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

/// Runs the source once for each number of other values from `others_before()`, and returns how often it called
/// `ran_out()`. After `refuse_one()`, Luau gets no memory the next time that it asks, until `refuse_no_more()`.
/// `pear()` and `pip()` are values without methods.
fn count_allocation_failures(modules: &'static [Module], host: &Host, source: &[u8]) -> u32 {
    thread_local! {
        static OTHERS: Cell<u32> = const { Cell::new(0) };
        static FAILURES: Cell<u32> = const { Cell::new(0) };
    }
    FAILURES.set(0);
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
        vm.offer(c"ran_out", || FAILURES.set(FAILURES.get() + 1))
            .unwrap();
        vm.add_require(Memory::new(&[]), modules, host.clone())
            .unwrap();
        vm.run(c"@main.luau", source).unwrap();
    }
    FAILURES.get()
}

struct Pear;
struct Pip;

const ONE_AND_OTHER: &[Module] = &[
    Module {
        name: c"@rust/one",
        functions: || vec![Offer::new(c"weigh", |_: &Pear| 1.0)],
        methods_of: Some(ObjectType::of::<Pear>()),
        modules: Vec::new,
        refused: Vec::new,
    },
    Module {
        name: c"@rust/other",
        functions: || vec![Offer::new(c"weigh", |_: &Pear| 2.0)],
        methods_of: Some(ObjectType::of::<Pear>()),
        modules: || {
            vec![Module {
                name: c"Pip",
                functions: || vec![Offer::new(c"count", |_: &Pip| 3.0)],
                methods_of: Some(ObjectType::of::<Pip>()),
                modules: Vec::new,
                refused: Vec::new,
            }]
        },
        refused: Vec::new,
    },
];

#[test]
fn a_module_that_runs_out_of_memory_leaves_the_methods_as_they_are() {
    let host = Host {
        allows: &["@rust/one", "@rust/other", "@rust/other/Pip"],
        ..Host::default()
    };
    let source = b"require('@rust/one')
        local others = {}
        for n = 1, others_before() do others[n] = { { n }, function() return n end, { [others] = n } } end
        refuse_one()
        local ok = pcall(function() require('@rust/other') end)
        refuse_no_more()
        if ok then
            assert(pear():weigh() == 2 and pip():count() == 3)
        else
            ran_out()
            assert(pear():weigh() == 1)
            assert(not pcall(function() pip():count() end))
        end";
    let failures = count_allocation_failures(ONE_AND_OTHER, &host, source);
    assert!(failures > 5, "{failures}");
}

#[test]
fn a_module_allowed_later_that_runs_out_of_memory_leaves_the_methods_as_they_are() {
    let host = Host {
        allows: &["@rust/other"],
        would_allow: &["@rust/other/Pip"],
        ..Host::default()
    };
    let source = b"local other = require('@rust/other')
        local value = pip()
        local others = {}
        for n = 1, others_before() do others[n] = { { n }, function() return n end, { [others] = n } } end
        local function read() return other.Pip end
        local function count() return value:count() end
        refuse_one()
        local ok = pcall(read)
        refuse_no_more()
        if not ok then
            ran_out()
            assert(not pcall(count))
            read()
        end
        assert(count() == 3)";
    // Only the text for the place and the note that the script has the module need memory here.
    let failures = count_allocation_failures(ONE_AND_OTHER, &host, source);
    assert!(failures > 0);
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
    vm.add_require(Memory::new(&[]), MODULES, Everything)
        .unwrap();
    let error = vm.run(c"@main.luau", b"require('@rust/mirror')");
    let error = error.unwrap_err();
    assert!(
        error.contains("too many modules inside each other"),
        "{error}"
    );
}

const DISK_AND_SHOP: &[Module] = &[
    Module {
        name: c"@rust/disk",
        functions: Vec::new,
        methods_of: None,
        modules: || {
            let inside = |name, modules| Module {
                name,
                functions: || vec![Offer::new(c"count", || 3.0)],
                methods_of: None,
                modules,
                refused: Vec::new,
            };
            let with_links: fn() -> Vec<Module> = || {
                vec![Module {
                    name: c"links",
                    functions: || vec![Offer::new(c"count", || 5.0)],
                    methods_of: None,
                    modules: Vec::new,
                    refused: Vec::new,
                }]
            };
            vec![inside(c"files", with_links), inside(c"disks", Vec::new)]
        },
        refused: || {
            vec![Refused {
                reason: "it is unsafe",
                names: "format",
            }]
        },
    },
    SHOP,
];

/// Runs the source as `main.luau`, next to a file `secret` that needs a permission.
fn run_with_disk(host: &Host, source: &str) -> Result<(), Error> {
    let files = Memory::new(&[(
        "/home/shop/secret.luau",
        "return require('@rust/shop').numbers.double(4)",
    )]);
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, DISK_AND_SHOP, host.clone()).unwrap();
    vm.run(c"@main.luau", source.as_bytes())
}

#[test]
fn a_module_inside_another_is_asked_for_when_a_script_reads_it() {
    let host = Host {
        would_allow: &["@rust/disk/files"],
        ..Host::default()
    };
    let source = "local disk = require('@rust/disk')
        for name in disk do error(name) end
        assert(disk.files.count() == 3 and disk.files.links.count() == 5)
        assert(disk.files == disk.files and disk == require('@rust/disk'))
        assert(disk.nothing == nil and disk['files\\0'] == nil and disk[3] == nil)
        assert(not pcall(function() return disk.format end))";
    run_with_disk(&host, source).unwrap();
    assert_eq!(
        *host.questions.borrow(),
        ["@rust/disk/files at main.luau:3"]
    );
}

#[test]
fn a_module_that_is_not_allowed_is_an_error_with_the_place() {
    let host = Host {
        would_allow: &["@rust/disk/files"],
        ..Host::default()
    };
    let source = "local disk = require('@rust/disk')\nlocal files = disk.files\nprint(disk.disks)";
    assert_eq!(
        run_with_disk(&host, source).unwrap_err(),
        "main.luau:3: no @rust/disk/disks"
    );
    let source = "assert(not pcall(function() return require('@rust/disk').disks end))";
    run_with_disk(&host, source).unwrap();
}

#[test]
fn a_module_that_is_allowed_from_the_start_is_there_without_a_question() {
    let host = Host {
        allows: &["@rust/disk/files"],
        ..Host::default()
    };
    let source = "local names = {}
        for name in require('@rust/disk') do table.insert(names, name) end
        assert(table.concat(names) == 'files')";
    run_with_disk(&host, source).unwrap();
    assert!(host.questions.borrow().is_empty());
}

#[test]
fn a_function_right_in_a_module_needs_the_permission_for_all_of_it() {
    const COUNTER: &[Module] = &[Module {
        name: c"@rust/counter",
        functions: || vec![Offer::new(c"count", || 3.0)],
        methods_of: None,
        modules: Vec::new,
        refused: Vec::new,
    }];
    let mut vm = Vm::new().unwrap();
    vm.add_require(Memory::new(&[]), COUNTER, Host::default())
        .unwrap();
    let error = vm.run(c"@main.luau", b"require('@rust/counter')");
    assert_eq!(error.unwrap_err(), "main.luau:1: no @rust/counter");
}

#[test]
fn a_file_of_the_host_can_need_a_permission() {
    let mut host = Host {
        allows: &["@rust/shop/numbers"],
        ..Host::default()
    };
    let source = "print('open')\nassert(require('./secret') == 8)";
    assert_eq!(
        run_with_disk(&host, source).unwrap_err(),
        "main.luau:2: no secret"
    );
    host.would_allow = &["secret"];
    run_with_disk(&host, source).unwrap();
}

#[test]
fn a_value_has_its_methods_once_the_script_has_the_module_with_its_type() {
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
    let run = |host: Host, source: &str| {
        let mut vm = Vm::new().unwrap();
        vm.offer(c"file", || Object::new(File)).unwrap();
        vm.add_require(Memory::new(&[]), FILES, host).unwrap();
        vm.run(c"@main.luau", source.as_bytes()).unwrap();
    };
    let module: &[&str] = &["@rust/disk/File"];
    let source = "require('@rust/disk')\nassert(file():read() == 3)";
    let allowed = Host {
        allows: module,
        ..Host::default()
    };
    run(allowed, source);
    let source = "local disk = require('@rust/disk')
        local function read() return file():read() end
        assert(not pcall(read))
        local works = pcall(function() return disk.File end)
        assert(works == EXPECTED and pcall(read) == EXPECTED)";
    let would_allow = Host {
        would_allow: module,
        ..Host::default()
    };
    run(would_allow, &source.replace("EXPECTED", "true"));
    run(Host::default(), &source.replace("EXPECTED", "false"));
}

/// Runs the source as `main.luau`, with these files and with bare packages or without. `ran()` counts the runs of a file.
fn run_bare(has_bare_packages: bool, files: &[(&str, &str)], source: &str) -> u32 {
    thread_local! {
        static RUNS: Cell<u32> = const { Cell::new(0) };
    }
    RUNS.set(0);
    let mut vm = Vm::new().unwrap();
    vm.offer(c"ran", || RUNS.set(RUNS.get() + 1)).unwrap();
    let files = Memory::new(files).with_bare_packages(has_bare_packages);
    vm.add_require(files, &[], Everything).unwrap();
    vm.run(c"@main.luau", source.as_bytes()).unwrap();
    RUNS.get()
}

const NO_PREFIX: &str = "require path must start with a valid prefix: ./, ../, or @";

#[test]
fn a_bare_name_is_an_error_without_bare_packages() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "pears": "./fruit" } }"#,
        ),
        ("/home/shop/fruit.luau", "return 3"),
    ];
    let source = format!(
        r#"local loaded, problem = pcall(require, 'pears')
        assert(not loaded and problem == 'error requiring module "pears": {NO_PREFIX}', problem)
        assert(require('@pears') == 3)"#
    );
    run_bare(false, &files, &source);
}

#[test]
fn a_bare_name_and_its_alias_get_one_module() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "pears": "./fruit" } }"#,
        ),
        ("/home/shop/fruit.luau", "ran() return {}"),
    ];
    for (first, second) in [
        ("pears", "@pears"),
        ("@pears", "pears"),
        ("PEARS", "@pears"),
        ("pears", "@Pears"),
    ] {
        let source = format!(
            "local pears = require('{first}')
            assert(rawequal(pears, require('{second}')))
            assert(rawequal(pears, require(('x{first}'):sub(2))))
            assert(rawequal(pears, require('{first}', 2, {{}})))"
        );
        assert_eq!(run_bare(true, &files, &source), 1, "{first} {second}");
    }
}

#[test]
fn a_bare_name_can_have_dashes_underscores_and_dots() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "-red": "./fruit", "_red": "./fruit", ".red": "./fruit", "r-e_d.2": "./fruit" } }"#,
        ),
        ("/home/shop/fruit.luau", "return {}"),
    ];
    let source = "for _, name in { '-red', '_red', '.red', 'r-e_d.2', 'R-E_D.2' } do
            assert(rawequal(require(name), require('@' .. name)), name)
        end";
    run_bare(true, &files, source);
}

#[test]
fn what_is_no_bare_name_is_as_without_bare_packages() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "pears": "./fruit", "5": "./fruit" } }"#,
        ),
        ("/home/shop/fruit/basket.luau", "return 3"),
    ];
    let source = format!(
        r#"for _, name in {{ 'pears/basket', 'my pears', 'pears ', 'p\xc3\xa9ars', 'pears\\basket', '', '.', '..', '...' }} do
            local loaded, problem = pcall(require, name)
            assert(not loaded and problem == `error requiring module "{{name}}": {NO_PREFIX}`, problem)
        end
        local function answer(...)
            return select(2, pcall(require, ...))
        end
        assert(answer('pears\0') == 'the path of a module cannot have a zero byte', answer('pears\0'))
        assert(answer() == "invalid argument #1 to 'require' (string expected, got nil)", answer())
        assert(answer({{}}) == "invalid argument #1 to 'require' (string expected, got table)", answer({{}}))
        assert(answer(5) == 'error requiring module "5": {NO_PREFIX}', answer(5))"#
    );
    for has_bare_packages in [false, true] {
        run_bare(has_bare_packages, &files, &source);
    }
}

#[test]
fn a_bare_name_goes_to_the_alias_of_a_configuration_or_of_the_host() {
    let stand = [("/stand/init.luau", "return 'of the host'")];
    for (configuration, content) in [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "pears": "./fruit", "stand": "./fruit" } }"#,
        ),
        (
            "/home/shop/.config.luau",
            "return { luau = { aliases = { pears = './fruit', stand = './fruit' } } }",
        ),
    ] {
        let fruit = ("/home/shop/fruit.luau", "return 'of the project'");
        let files = [(configuration, content), fruit, stand[0]];
        let source = "for _, at in { '', '@' } do
                assert(require(at .. 'pears') == 'of the project')
                assert(require(at .. 'stand') == 'of the host')
            end";
        run_bare(true, &files, source);
    }
}

#[test]
fn aliases_that_only_differ_in_case_are_the_same_for_a_bare_name() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "Pears": "./red", "pears": "./yellow" } }"#,
        ),
        ("/home/shop/red.luau", "return 'red'"),
        ("/home/shop/yellow.luau", "return 'yellow'"),
    ];
    let source = "for _, name in { 'pears', 'Pears', 'PEARS' } do
            local bare = { pcall(require, name) }
            local alias = { pcall(require, '@' .. name) }
            assert(bare[1] == alias[1] and bare[2] == alias[2], name)
        end";
    run_bare(true, &files, source);
}

#[test]
fn bare_packages_leave_other_paths_as_they_are() {
    let files = [
        (
            "/home/shop/src/init.luau",
            "return require('@self/pears') + require('./apples')",
        ),
        ("/home/shop/src/pears.luau", "return 3"),
        ("/home/shop/apples.luau", "return 5"),
        ("/home/shop/pears.luau", "return 7"),
    ];
    let source = "assert(require('./pears') == 7)
        assert(require('./src') == 8)
        for _, name in { 'pears', 'apples' } do
            local loaded, problem = pcall(require, name)
            assert(not loaded and string.find(problem, `@{name} is not a valid alias`, 1, true), problem)
        end";
    run_bare(true, &files, source);
}

#[test]
fn a_package_gets_its_own_dependencies_by_bare_name() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "pears": "./packages/pears/src", "plums": "./plums", "figs": "./figs" } }"#,
        ),
        ("/home/shop/plums.luau", "return 'of the project'"),
        ("/home/shop/figs.luau", "return 'figs'"),
        (
            "/home/shop/packages/pears/.luaurc",
            r#"{ "aliases": { "plums": "../plums/plums" } }"#,
        ),
        (
            "/home/shop/packages/pears/src/init.luau",
            "local found, problem = pcall(require, 'figs')
            assert(not found and string.find(problem, '@figs is not a valid alias'), problem)
            return { plums = require('plums'), seeds = require('@self/helper') }",
        ),
        (
            "/home/shop/packages/pears/src/helper.luau",
            "return require('./seeds')",
        ),
        ("/home/shop/packages/pears/src/seeds.luau", "return 'seeds'"),
        ("/home/shop/packages/plums/plums.luau", "return 'of pears'"),
    ];
    let source = "local pears = require('pears')
        assert(pears.plums == 'of pears' and pears.seeds == 'seeds')
        assert(require('plums') == 'of the project' and require('figs') == 'figs')";
    run_bare(true, &files, source);
}

#[test]
fn a_bare_name_needs_the_same_permission_as_its_alias() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "hidden": "./secret" } }"#,
        ),
        ("/home/shop/secret.luau", "return 3"),
    ];
    for would_allow in [&["secret"][..], &[]] {
        let [bare, alias] = ["hidden", "@hidden"].map(|name| {
            let host = Host {
                would_allow,
                ..Host::default()
            };
            let mut vm = Vm::new().unwrap();
            let files = Memory::new(&files).with_bare_packages(true);
            vm.add_require(files, &[], host.clone()).unwrap();
            let source = format!("assert(require('{name}') == 3)");
            let ended = vm.run(c"@main.luau", source.as_bytes());
            (
                ended.map_err(|error| error.to_string()),
                host.questions.take(),
            )
        });
        assert_eq!(bare, alias);
        assert_eq!(bare.0.is_ok(), !would_allow.is_empty(), "{bare:?}");
        assert_eq!(bare.1, ["secret at main.luau:1"]);
    }
}

#[test]
fn a_file_loaded_by_bare_name_cannot_yield() {
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "pears": "./fruit" } }"#,
        ),
        ("/home/shop/fruit.luau", "coroutine.yield()"),
    ];
    let source = "for _, name in { 'pears', '@pears' } do
            local loaded, problem = pcall(require, name)
            assert(not loaded and string.find(problem, 'can not yield'), problem)
        end";
    run_bare(true, &files, source);
}

/// A host whose scripts can write `stand:pears` and `stand://fruit/pears`, and that keeps `@rust` for its own files in `/stand`.
struct WithSchemes(Memory);

impl Files for WithSchemes {
    fn locate(&self, name: &Path) -> Option<PathBuf> {
        self.0.locate(name)
    }

    fn name(&self, file: &Path) -> PathBuf {
        self.0.name(file)
    }

    fn real_path(&self, path: &Path) -> Option<PathBuf> {
        self.0.real_path(path)
    }

    fn is_directory(&self, path: &Path) -> bool {
        self.0.is_directory(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.0.read(path)
    }

    fn alias(&self, name: &str, from: &Path) -> Option<PathBuf> {
        self.0.alias(name, from)
    }

    fn has_schemes(&self) -> bool {
        true
    }

    fn offers_rust(&self, name: &str, from: &Path) -> bool {
        name != "rust" || from.starts_with("/stand")
    }
}

fn run_with_schemes(files: &[(&str, &str)], source: &str) {
    let mut vm = Vm::new().unwrap();
    let files = WithSchemes(Memory::new(files));
    vm.add_require(files, &[SHOP], Everything).unwrap();
    vm.run(c"@main.luau", source.as_bytes()).unwrap();
}

#[test]
fn a_name_with_a_scheme_is_that_of_its_alias() {
    let files = [
        ("/stand/pears.luau", "return {}"),
        ("/stand/fruit/pears.luau", "return {}"),
        ("/stand/fruit/red-1.0_a.luau", "return 'red'"),
    ];
    let source = "local pears = require('@stand/pears')
        assert(rawequal(pears, require('stand:pears')) and rawequal(pears, require('Stand:pears')))
        local inside = require('stand://fruit/pears')
        assert(rawequal(inside, require('@stand/fruit/pears')) and rawequal(inside, require('Stand://fruit/pears')))
        assert(not rawequal(inside, pears))
        assert(require('stand://fruit/red-1.0_a') == 'red')
        for _, name in { 'other:pears', 'other://fruit/pears' } do
            local loaded, problem = pcall(require, name)
            assert(not loaded and string.find(problem, '@other is not a valid alias', 1, true), problem)
        end";
    run_with_schemes(&files, source);
}

#[test]
fn a_malformed_name_with_a_scheme_is_as_without_schemes() {
    let files = [
        ("/stand/pears.luau", "return {}"),
        ("/stand/fruit/pears.luau", "return {}"),
        ("/stand/fruit/red/pears.luau", "return {}"),
    ];
    let source = format!(
        r#"for _, name in {{
            'stand', ':pears', 'stand:', 'stand::pears', 'stand:fruit/pears', 'stand:..', ' stand:pears',
            'stand:/pears', 'stand:/fruit/pears', 'stand://', 'stand://pears', 'stand:///pears', 'stand://fruit/',
            'stand:///fruit/pears', 'stand://fruit//pears', 'stand://fruit/pears/', 'stand://fruit/red/pears',
            'stand://../pears', 'stand://./pears', 'stand://fruit/..', 'stand://fruit/../pears',
            '://fruit/pears', '..://fruit/pears', ' stand://fruit/pears', 'stand://fruit/pears ',
            'stand://fruit/pe%61rs', 'stand://fruit%2Fpears', 'stand://fruit/pears?ripe', 'stand://fruit/pears#ripe',
            'stand://me@fruit/pears', 'stand://fruit:80/pears', 'stand://fruit\\pears',
        }} do
            local loaded, problem = pcall(require, name)
            assert(not loaded and problem == `error requiring module "{{name}}": {NO_PREFIX}`, problem)
        end
        for _, name in {{ 'stand:pears\0', 'stand://fruit/pears\0', 'stand://fruit\0/pears' }} do
            local loaded, problem = pcall(require, name)
            assert(not loaded and problem == 'the path of a module cannot have a zero byte', problem)
        end"#
    );
    run_with_schemes(&files, &source);
}

#[test]
fn a_name_with_a_scheme_is_an_error_without_schemes() {
    let files = [
        ("/stand/pears.luau", "return {}"),
        ("/stand/fruit/pears.luau", "return {}"),
    ];
    let source = format!(
        r#"for _, name in {{ 'stand:pears', 'stand://fruit/pears' }} do
            local loaded, problem = pcall(require, name)
            assert(not loaded and problem == `error requiring module "{{name}}": {NO_PREFIX}`, problem)
        end"#
    );
    for has_bare_packages in [false, true] {
        run_bare(has_bare_packages, &files, &source);
    }
}

#[test]
fn a_host_can_keep_rust_modules_for_its_own_files() {
    let files = [
        (
            "/stand/numbers.luau",
            "return require('@rust/shop').numbers.double(2)",
        ),
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "mine": "@rust/shop" } }"#,
        ),
    ];
    // Also once a file of the host has loaded it.
    let source = "for _ = 1, 2 do
            for _, name in { '@rust/shop', 'rust:shop', 'rust://shop/numbers', '@RUST/shop', '@mine' } do
                local loaded, problem = pcall(require, name)
                assert(not loaded and string.find(problem, '@rust is not a valid alias', 1, true), problem)
            end
            assert(require('@stand/numbers') == 4)
        end";
    run_with_schemes(&files, source);
    let files = [
        (
            "/home/shop/.luaurc",
            r#"{ "aliases": { "rust": "./mine" } }"#,
        ),
        ("/home/shop/mine/shop.luau", "return 'mine'"),
    ];
    run_with_schemes(&files, "assert(require('@rust/shop') == 'mine')");
}

const TOOLS: Module = Module {
    name: c"@test/luau",
    functions: luau_functions,
    methods_of: None,
    modules: Vec::new,
    refused: Vec::new,
};

const VMS: Module = Module {
    name: c"@test/vm",
    functions: vm_functions,
    methods_of: None,
    modules: Vec::new,
    refused: Vec::new,
};

/// Runs the source as `main.luau`, which has Luau's own tools as `luau`.
#[track_caller]
fn run_with_tools(files: impl Files + 'static, source: &str) {
    let mut vm = Vm::new().unwrap();
    vm.add_require(files, &[SHOP, TOOLS], Everything).unwrap();
    let source = format!("local luau = require('@test/luau')\n{source}");
    vm.run(c"@main.luau", source.as_bytes()).unwrap();
}

/// The files of [`WithSchemes`] itself, which are the only ones that get `@rust`.
const OF_HOST: [(&str, &str); 3] = [
    (
        "/stand/numbers.luau",
        "return require('@rust/shop').numbers.double(2)",
    ),
    (
        "/stand/maker.luau",
        "return require('@test/vm').create('@rust/shop')",
    ),
    (
        "/stand/.luaurc",
        r#"{ "aliases": { "mine": "@rust/shop" } }"#,
    ),
];

#[test]
fn a_loaded_source_gets_no_rust_modules_of_the_host_by_its_name() {
    let source = "assert(require('@stand/numbers') == 4)
        for _, name in { '@/stand/numbers.luau', '@/stand/other.luau' } do
            for _, module in { '@rust/shop', '@RUST/shop', 'rust:shop', '@mine' } do
                for _, text in {
                    `return require('{module}')`,
                    `local is_there, answer = pcall(require, '{module}') assert(is_there, answer)`,
                    `return (function() return (require('{module}')) end)()`,
                } do
                    local loaded, problem = pcall(luau.load(luau.compile(text), name))
                    assert(not loaded and string.find(problem, '@rust is not a valid alias', 1, true), problem)
                end
            end
        end";
    run_with_tools(WithSchemes(Memory::new(&OF_HOST)), source);
}

/// Also if such a source is the first to ask for the file.
#[test]
fn a_file_of_the_host_gets_its_rust_modules_beside_loaded_sources() {
    let source = "local code = luau.compile('return require(\"@stand/numbers\")')
        assert(luau.load(code, '@/stand/other.luau')() == 4)";
    run_with_tools(WithSchemes(Memory::new(&OF_HOST)), source);
}

#[test]
fn a_loaded_source_gets_no_rust_modules_of_the_host_after_many_names() {
    let source = "local code = luau.compile('return require(\"@rust/shop\")')
        for count = 1, 1100 do luau.load(code, `=text{count}`) end
        local loaded, problem = pcall(luau.load(code, '@/stand/other.luau'))
        assert(not loaded and string.find(problem, '@rust is not a valid alias', 1, true), problem)";
    run_with_tools(WithSchemes(Memory::new(&OF_HOST)), source);
}

#[test]
fn a_loaded_source_gets_the_rust_modules_of_a_host_that_offers_them_to_all() {
    let source = "local code = luau.compile('return require(\"@rust/shop\").numbers.double(4)')
        for _, name in { '@main.luau', '@/stand/other.luau' } do
            assert(luau.load(code, name)() == 8)
        end";
    run_with_tools(Memory::new(&OF_HOST), source);
}

/// The other VM starts with the name of the source that creates it.
#[test]
fn a_loaded_source_gets_no_rust_modules_of_the_host_in_another_vm() {
    fn open() -> Vm {
        let mut vm = Vm::new().unwrap();
        let files = WithSchemes(Memory::new(&OF_HOST));
        vm.add_require(files, &[SHOP, TOOLS, VMS], Everything)
            .unwrap();
        vm
    }
    let mut vm = open();
    vm.add_child_vms(|| Ok(open()));
    let source = b"local luau = require('@test/luau')
        assert(type(require('@stand/maker')) == 'table')
        local code = luau.compile('local made = require(\"@test/vm\").create(\"@rust/shop\") return made')
        for _, name in { '@/stand/maker.luau', '@/stand/other.luau' } do
            local created, problem = pcall(luau.load(code, name))
            assert(not created and string.find(problem, '@rust is not a valid alias', 1, true), problem)
        end";
    vm.run(c"@main.luau", source).unwrap();
}

/// Modules that return a number, and others that require them by the alias of a configuration.
const WITH_ALIAS: [(&str, &str); 8] = [
    (
        "/home/shop/.luaurc",
        r#"{ "aliases": { "fruit": "./fruit" } }"#,
    ),
    ("/home/shop/main.luau", ""),
    ("/home/shop/fruit/pears.luau", "--!strict\nreturn 3"),
    ("/home/shop/fruit/red/pears.luau", "--!strict\nreturn 5"),
    (
        "/home/shop/short.luau",
        "--!strict\nreturn require('fruit:pears')",
    ),
    (
        "/home/shop/upper.luau",
        "--!strict\nreturn require('Fruit:pears')",
    ),
    (
        "/home/shop/long.luau",
        "--!strict\nreturn require('fruit://red/pears')",
    ),
    (
        "/home/shop/malformed.luau",
        "--!strict\nreturn require('fruit:red/pears')",
    ),
];

#[test]
fn require_and_the_tools_take_the_same_names_with_a_scheme() {
    let source = format!(
        r#"local from = '@/home/shop/main.luau'
        for name, alias in {{
            ['fruit:pears'] = '@fruit/pears', ['Fruit:pears'] = '@fruit/pears', ['fruit://red/pears'] = '@fruit/red/pears',
        }} do
            assert(require(name) == require(alias), name)
            assert(luau.resolveModule(name, from) == luau.resolveModule(alias, from), name)
        end
        for _, name in {{ 'fruit:red/pears', 'fruit://pears', 'fruit:', ':pears', 'fruit:pears\0' }} do
            assert(not pcall(require, name), name)
            local is_found, answer = pcall(luau.resolveModule, name, from)
            assert(not is_found and answer == '{NO_PREFIX}', answer)
        end
        for name, tag in {{ short = 'number', upper = 'number', long = 'number', malformed = 'any' }} do
            assert(luau.typeofModule(`/home/shop/{{name}}.luau`).head[1].tag == tag, name)
        end"#
    );
    run_with_tools(WithSchemes(Memory::new(&WITH_ALIAS)), &source);
}

#[test]
fn the_tools_take_no_name_with_a_scheme_without_schemes() {
    let source = format!(
        "for _, name in {{ 'fruit:pears', 'fruit://red/pears' }} do
            local is_found, answer = pcall(luau.resolveModule, name, '@/home/shop/main.luau')
            assert(not is_found and answer == '{NO_PREFIX}', answer)
        end
        for _, name in {{ 'short', 'long' }} do
            assert(luau.typeofModule(`/home/shop/{{name}}.luau`).head[1].tag == 'any', name)
        end"
    );
    for has_bare_packages in [false, true] {
        let files = Memory::new(&WITH_ALIAS).with_bare_packages(has_bare_packages);
        run_with_tools(files, &source);
    }
}

/// The name is so long that Luau has to ask for memory to put the `@` before it.
#[test]
fn a_bare_name_without_memory_is_an_error() {
    let mut vm = Vm::new().unwrap();
    vm.offer(c"refuse_one", || ALLOCATIONS_LEFT.set(Some(0)))
        .unwrap();
    vm.offer(c"refuse_no_more", || ALLOCATIONS_LEFT.set(None))
        .unwrap();
    let files = Memory::new(&[]).with_bare_packages(true);
    vm.add_require(files, &[], Everything).unwrap();
    let source = b"local name = string.rep('p', 5000)
        refuse_one()
        local loaded, problem = pcall(require, name)
        refuse_no_more()
        assert(not loaded and problem == 'not enough memory', problem)
        local _, problem = pcall(require, name)
        assert(string.find(problem, 'is not a valid alias', 1, true), problem)";
    vm.run(c"@main.luau", source).unwrap();
}
