use std::{
    any::Any,
    ffi::c_void,
    io,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Barrier, Condvar, LazyLock, Mutex, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use neoc_module::{
    Data, KeptData,
    interface::{
        self, Function, List, MAX_PARAMETERS, Module, NamedData, Payload, Returned, flag, kind,
    },
};

use tokio::sync::Semaphore;

use super::{Arguments, CanceledWithCall, MOST_THREADS, NativeModule, OwnArguments, SharedThreads};
use crate::{Everything, Files, NativeLibrary, Permissions, Vm};

mod anything;
mod arguments;
mod as_lute;
mod asking;
mod from_neoc;
mod hives;
mod in_results;
mod items;
mod loops;
mod objects;
mod offers;
mod several;
mod shop;
mod waits;

/// Every file is this module, and none has a content.
struct Library(&'static Module);

impl Files for Library {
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

    fn native_library(&self, file: &Path) -> Result<Option<NativeLibrary>, String> {
        Ok(Some(NativeLibrary {
            path: file.with_extension("so"),
            module_to_allow: "pears".to_owned(),
            origin: "pears/native.luau".to_owned(),
        }))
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

const TASK: crate::Module = crate::Module {
    name: c"@lute/task",
    functions: crate::task_functions,
    refused: Vec::new,
    methods_of: None,
    modules: Vec::new,
};

fn run(module: &'static Module, script: &str) -> Result<(), String> {
    run_with(Everything, module, script)
}

fn run_with(
    permissions: impl Permissions + 'static,
    module: &'static Module,
    script: &str,
) -> Result<(), String> {
    let mut vm = Vm::new()?;
    vm.add_require(Library(module), &[], permissions)?;
    let script = format!("local native = require(\"./native\") {script}");
    vm.run(c"@main.luau", script.as_bytes())
}

/// A module with one function.
fn module_with(
    name: &'static [u8],
    parameters: &'static [u32],
    result: u32,
    call: interface::Call,
) -> &'static Module {
    let functions = keep([Function {
        name: List::new(name),
        parameters: List::new(parameters),
        result,
        flags: 0,
        call,
    }]);
    module_of(functions)
}

fn module_of(functions: &'static [Function]) -> &'static Module {
    keep(Module {
        name: List::new(b""),
        functions: List::new(functions),
        modules: List::new(&[]),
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

#[test]
fn every_kind_of_value_gets_through() {
    static MODULE: OnceLock<&Module> = OnceLock::new();
    let module = MODULE.get_or_init(|| {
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
        module,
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
    static MODULE: OnceLock<&Module> = OnceLock::new();
    let module = MODULE.get_or_init(|| {
        neoc_module::Module::new()
            .function("same", |data: Data| data)
            .function("kind", |data: Data| {
                let kind = match data {
                    Data::Nothing => "Nothing",
                    Data::Boolean(_) => "Boolean",
                    Data::Number(_) => "Number",
                    Data::Text(_) => "Text",
                    Data::Bytes(_) => "Bytes",
                    Data::List(_) => "List",
                    Data::Map(_) => "Map",
                };
                kind.to_owned()
            })
            .function("positive", |number: f64| (number > 0.0).then_some(number))
            .function("holes", || {
                Data::List(vec![1.0.into(), Data::Nothing, 3.0.into()])
            })
            .function("wide", |count: u32| {
                Data::List(vec![Data::Boolean(true); count as usize])
            })
            .function("deep", |depth: u32| {
                (0..depth).fold(Data::Nothing, |data, _| Data::List(vec![data]))
            })
            .into_library()
    });
    run(
        module,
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

        local function nested(depth, inner)
            local data = inner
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
        -- The list counts too, in both directions.
        assert(#native.same(native.wide(32767)) == 32767)
        assert(message(native.wide, 32768):find("the native module made more than 32768 values", 1, true))
        assert(message(native.same, table.create(32768, true)):find("without more than 32768 values", 1, true))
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
            ["more than 32768 values"] = wide,
            ["more than 1048576 bytes of text"] = table.create(1025, string.rep("x", 1024)),
        } do
            local expected = "invalid argument #1 to 'same' (plain data expected, without " .. problem .. ")"
            assert(message(native.same, data):find(expected, 1, true), message(native.same, data))
        end
        assert(message(native.same, itself):find("in each other", 1, true))
        -- One that is there twice counts with what is in it, wherever it is.
        local half = nested(50)
        native.same({ half, nested(49, half) })
        assert(message(native.same, { half, nested(50, half) }):find("in each other", 1, true))
        -- Without values, so it would count for nothing, and take long if each place read it again.
        local emptied = table.create(1000000, true)
        for index = 1, #emptied do emptied[index] = nil end
        local places = { emptied }
        for _ = 1, 98 do places = { places, emptied } end
        native.same(places)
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
        result: kind::NOTHING,
        flags: 32,
        call: no_call,
    }]);
    let error = run(module_of(functions), "").unwrap_err();
    assert!(
        error.contains("'f' needs a newer version of neoc"),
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

/// A module that has these.
fn module_around(modules: Vec<Module>) -> Module {
    Module {
        name: List::new(b"inner"),
        functions: List::new(&[]),
        modules: List::new(keep_all(modules)),
    }
}

#[test]
fn a_function_on_another_thread_works_as_any_other() {
    static MODULE: OnceLock<&Module> = OnceLock::new();
    let module = MODULE.get_or_init(|| {
        fn first_word(text: &str) -> &str {
            text.split(' ').next().unwrap_or_default()
        }
        fn broken() {
            panic!("a bug");
        }
        fn first_byte(bytes: &[u8]) -> &[u8] {
            &bytes[..1]
        }
        neoc_module::Module::new()
            .function_on_thread("first_word", first_word)
            .function_on_thread("first_byte", first_byte)
            .function_on_thread("same", |data: Data| data)
            .function_on_thread("add", |one: u64, other: u8| one + u64::from(other))
            .function_on_thread("broken", broken)
            .function_on_thread("is_here", || std::thread::current().name() == Some(HERE))
            .function("is_here_at_once", || {
                std::thread::current().name() == Some(HERE)
            })
            .into_library()
    });
    const HERE: &str = "the thread of the script";
    let thread = std::thread::Builder::new().name(HERE.to_owned());
    let run = || {
        run(
            module,
            r#"
            -- Only the call has these texts.
            assert(native.first_word(string.rep("pears", 1000) .. " and more") == string.rep("pears", 1000))
            assert(native.first_byte("\xff\0") == "\xff")
            assert(native.same({ { size = 3 } })[1].size == 3)
            assert(tostring(native.add(native.add(0, 255), 1)) == "256")
            assert(native.is_here_at_once() and not native.is_here())
            local _, problem = pcall(native.broken)
            assert(problem == "broken: a bug", problem)
            local _, problem = pcall(native.add, 0, 256)
            assert(string.find(problem, "invalid argument #2 to 'add'", 1, true), problem)
            "#,
        )
    };
    let thread = thread.stack_size(Vm::STACK_SIZE);
    std::thread::scope(|scope| thread.spawn_scoped(scope, run).unwrap().join().unwrap()).unwrap();
}

/// For a test that keeps one of the threads for native functions while it waits for another. Two such tests at once could each wait for
/// what the other has.
static KEEPS_THREADS: Mutex<()> = Mutex::new(());

#[test]
fn calls_on_other_threads_have_only_so_much_memory_and_so_many_threads() {
    let _keeps_threads = KEEPS_THREADS.lock().unwrap_or_else(PoisonError::into_inner);
    static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    static SOLD: AtomicU32 = AtomicU32::new(0);
    static WAITING: AtomicU32 = AtomicU32::new(0);
    fn wait(_text: &str) {
        WAITING.fetch_add(1, Ordering::Relaxed);
        let is_open = GATE.0.lock().unwrap();
        drop(GATE.1.wait_while(is_open, |is_open| !*is_open).unwrap());
        WAITING.fetch_sub(1, Ordering::Relaxed);
    }
    #[expect(clippy::too_many_arguments)]
    #[rustfmt::skip]
    fn wait_with_all(text: &str, _: &str, _: &str, _: &str, _: &str, _: &str, _: &str, _: &str) {
        wait(text);
    }
    #[expect(clippy::too_many_arguments)]
    #[rustfmt::skip]
    fn take_all(_: &str, _: &str, _: &str, _: &str, _: &str, _: &str, _: &str, _: &str) {}
    fn open() {
        *GATE.0.lock().unwrap() = true;
        GATE.1.notify_all();
    }
    static MODULE: OnceLock<&Module> = OnceLock::new();
    let module = MODULE.get_or_init(|| {
        neoc_module::Module::new()
            .function_on_thread("wait", wait)
            .function_on_thread("take", |_data: Data| ())
            .function_on_thread("wait_with_all", wait_with_all)
            .function_on_thread("take_all", take_all)
            .function_on_thread("is_one", |_data: Data, other: Data| {
                matches!(other, Data::Nothing)
            })
            .function_on_thread("sell", || {
                SOLD.fetch_add(1, Ordering::Relaxed);
            })
            .function_on_thread("nothing", || ())
            .function("open", open)
            .function("waiting", || WAITING.load(Ordering::Relaxed))
            .function("sold", || SOLD.load(Ordering::Relaxed))
            .function("most_threads", || MOST_THREADS as u32)
            .into_library()
    });
    let mut vm = Vm::new().unwrap();
    vm.limit(crate::Limits {
        memory: Some(16 << 20),
        ..crate::Limits::default()
    });
    vm.add_require(Library(module), &[TASK], Everything)
        .unwrap();

    let fill = br#"
        local task = require("@lute/task")
        local native = require("./native")
        local text = string.rep("x", 1048576)
        local no_room = "no memory for the arguments of this call: with what the script and its waiting calls hold, that is more than the limit of 16 MiB"

        -- What is garbage at once makes no call fail.
        local long = string.rep("z", 1572864)
        for letter = 65, 68 do string.rep(string.char(letter), 1048576) end
        native.take_all(long, long, long, long, long, long, long, long)
        long = nil

        local calls = 0
        local problem
        local function start(text)
            calls += 1
            task.spawn(function()
                local works, error = pcall(native.wait, text)
                problem = problem or not works and error
            end)
        end
        -- What was little garbage before a call does not stop the script after it.
        local call = coroutine.create(native.wait_with_all)
        calls += 1
        buffer.create(6500000)
        task.spawn(call, text, text, text, text, text, text, text, text)
        buffer.create(1000000)

        -- What each row needs only for a moment does not add up.
        for _ = 1, 3 do start(text) end
        local rows = {}
        for row = 1, 1500 do rows[row] = table.create(20, row) end
        native.take(rows)
        rows = nil

        -- An argument that finds room only without garbage is read twice, and the script passes no other.
        start(text)
        local mixed = table.create(10000, 1)
        for _ = 1, 16 do table.insert(mixed, (string.rep("y", 65000))) end
        native.nothing()
        string.rep("g", 1048576)
        assert(native.is_one(mixed))
        mixed = nil

        repeat
            start(text)
        until problem
        assert(string.find(problem, no_room, 1, true), problem)
        assert(calls > 6 and calls <= 9, calls)
        -- Luau has the text once, but the copy has it 16 times.
        local _, problem = pcall(native.take, table.create(16, string.rep("y", 65500)))
        assert(problem == no_room, problem)
        for _ = calls, native.most_threads() do start("") end
        while native.waiting() < native.most_threads() do task.wait(0.01) end

        -- Luau gets only what the calls leave, so this ends the script. They go on.
        string.rep("x", 4194304)
    "#;
    let mut run_until_limit = |script| {
        let error = vm.run(c"@main.luau", script).unwrap_err();
        let limit = "the script needs more memory than its limit of 16 MiB";
        assert!(error.contains(limit), "{error}");
    };
    run_until_limit(fill.as_slice());

    let sell_too_late = br#"
        local task = require("@lute/task")
        -- No thread is free, so this does not start before the script ends.
        task.spawn(require("./native").sell)
        task.wait(0.05)
        string.rep("x", 4194304)
    "#;
    run_until_limit(sell_too_late.as_slice());

    let open = br#"
        local task = require("@lute/task")
        local native = require("./native")
        native.open()
        native.nothing()
        assert(native.sold() == 0)
        native.sell()
        assert(native.sold() == 1)

        -- What the calls held is free again, once their threads are done with it.
        while native.waiting() > 0 do task.wait(0.01) end
        local text = string.rep("x", 4194304)
        while not pcall(native.wait, text) do task.wait(0.01) end
    "#;
    vm.run(c"@main.luau", open).unwrap();
}

#[test]
fn all_vms_together_have_only_so_many_threads() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    static MOST: AtomicU32 = AtomicU32::new(0);
    fn work() {
        MOST.fetch_max(CALLS.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(5));
        CALLS.fetch_sub(1, Ordering::Relaxed);
    }
    static MODULE: OnceLock<&Module> = OnceLock::new();
    let module = MODULE.get_or_init(|| {
        neoc_module::Module::new()
            .function_on_thread("work", work)
            .into_library()
    });
    let script = "for _ = 1, 40 do coroutine.resume(coroutine.create(native.work)) end";
    std::thread::scope(|scope| {
        for _ in 0..3 {
            let thread = std::thread::Builder::new().stack_size(Vm::STACK_SIZE);
            thread
                .spawn_scoped(scope, || run(module, script).unwrap())
                .unwrap();
        }
    });
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
    assert!(MOST.load(Ordering::Relaxed) <= MOST_THREADS as u32);
}

#[test]
fn vms_that_share_threads_leave_the_others_to_the_rest() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    static MOST: AtomicU32 = AtomicU32::new(0);
    fn work() {
        MOST.fetch_max(CALLS.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(5));
        CALLS.fetch_sub(1, Ordering::Relaxed);
    }
    static MODULE: OnceLock<&Module> = OnceLock::new();
    let module = MODULE.get_or_init(|| {
        neoc_module::Module::new()
            .function_on_thread("work", work)
            .into_library()
    });
    let threads = SharedThreads::new(2);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            let threads = threads.clone();
            let run = move || {
                let mut vm = Vm::new().unwrap();
                vm.add_require(Library(module), &[], Everything).unwrap();
                vm.share_threads(threads);
                let script = b"local native = require('./native')
                    for _ = 1, 20 do coroutine.resume(coroutine.create(native.work)) end";
                vm.run(c"@main.luau", script).unwrap();
            };
            let thread = std::thread::Builder::new().stack_size(Vm::STACK_SIZE);
            thread.spawn_scoped(scope, run).unwrap();
        }
    });
    // All have run, and none was refused.
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
    assert!(MOST.load(Ordering::Relaxed) <= 2);
}

#[test]
fn an_answer_keeps_its_shared_thread_until_the_script_has_it() {
    static THREADS: LazyLock<SharedThreads> = LazyLock::new(|| SharedThreads::new(2));
    static BOTH: Barrier = Barrier::new(2);
    static FREE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    static MODULE: OnceLock<&Module> = OnceLock::new();
    static IS_MEETING: AtomicBool = AtomicBool::new(false);
    fn meet() {
        BOTH.wait();
    }
    fn meet_on_thread() {
        IS_MEETING.store(true, Ordering::Relaxed);
        meet();
    }
    fn note_free() {
        // Enough for the function on the other thread to return.
        std::thread::sleep(std::time::Duration::from_millis(50));
        FREE.lock().unwrap().push(THREADS.0.available_permits());
    }
    let module = MODULE.get_or_init(|| {
        neoc_module::Module::new()
            .function_on_thread("return_now", || {})
            .function_on_thread("meet", meet_on_thread)
            .function("is_meeting", || IS_MEETING.load(Ordering::Relaxed))
            .function("meet_in_script", meet)
            .function("note_free", note_free)
            .into_library()
    });
    let mut vm = Vm::new().unwrap();
    vm.add_require(Library(module), &[TASK], Everything)
        .unwrap();
    vm.share_threads(THREADS.clone());
    // `meet` needs a thread before the script stops in `meet_in_script`: after that, nothing could give it one, and other tests can have all
    // of them for a moment.
    let script = b"local native = require('./native')
        local task = require('@lute/task')
        coroutine.resume(coroutine.create(function()
            native.return_now()
            while not native.is_meeting() do task.wait(0.001) end
            native.meet_in_script()
            native.note_free()
        end))
        native.meet()
        native.note_free()";
    vm.run(c"@main.luau", script).unwrap();
    assert_eq!(*FREE.lock().unwrap(), [1, 2]);
}

#[test]
fn a_canceled_call_gives_its_memory_back_before_a_thread_is_free() {
    let function = keep(Function {
        name: List::new(b"f"),
        parameters: List::new(&[]),
        result: kind::NOTHING,
        flags: flag::ON_THREAD,
        call: no_call,
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let limiter = crate::limits::Limiter::new();
    static FREE: Semaphore = Semaphore::const_new(1);
    let (free_thread, is_free) = std::sync::mpsc::channel::<()>();
    runtime.spawn_blocking(move || is_free.recv());
    let call = CanceledWithCall::start(
        runtime.handle(),
        function,
        OwnArguments {
            arguments: Arguments {
                payloads: [Payload { unsigned: 0 }; MAX_PARAMETERS],
                _kept: KeptData::default(),
                _objects: (),
            },
            _held: limiter.hold(1),
        },
        FREE.try_acquire().unwrap(),
    );
    assert_eq!(limiter.held_by_calls(), 1);
    drop(call);
    assert_eq!(limiter.held_by_calls(), 0);
    // Or else a script could fill the memory with tasks that never start.
    assert_eq!(FREE.available_permits(), 0);
    free_thread.send(()).unwrap();
    drop(runtime.block_on(FREE.acquire()).unwrap());
}

#[test]
fn modules_are_only_so_deep_in_each_other() {
    let nested = |depth| {
        let innermost = module_around(Vec::new());
        keep((1..depth).fold(innermost, |module, _| module_around(vec![module])))
    };
    let script = "for _ = 2, 100 do native = native.inner end assert(native.inner == nil)";
    run(nested(100), script).unwrap();
    let error = run(nested(101), "").unwrap_err();
    assert!(
        error.contains("it has more than 100 modules in each other"),
        "{error}"
    );
}

#[test]
fn few_modules_cannot_stand_for_endlessly_many() {
    // Both modules in each one have the same two inside.
    let mut inside = List::new(&[]);
    for _ in 0..50 {
        let twin = || Module {
            name: List::new(b"twin"),
            functions: List::new(&[]),
            modules: inside,
        };
        inside = List::new(keep_all(vec![twin(), twin()]));
    }
    let module = Module {
        name: List::new(b""),
        functions: List::new(&[]),
        modules: inside,
    };
    let error = run(keep(module), "").unwrap_err();
    assert!(
        error.contains("it has more than 65536 functions and modules"),
        "{error}"
    );
}

#[test]
fn the_module_of_the_library_counts_too() {
    let functions = |count| {
        let function = |_| Function {
            name: List::new(b"f"),
            parameters: List::new(&[]),
            result: kind::NOTHING,
            flags: 0,
            call: no_call,
        };
        module_of(keep_all((0..count).map(function).collect()))
    };
    run(functions(65_535), "").unwrap();
    let error = run(functions(65_536), "").unwrap_err();
    assert!(
        error.contains("it has more than 65536 functions and modules"),
        "{error}"
    );
}

#[test]
fn long_names_can_share_memory_but_not_without_end() {
    let long = "x".repeat(1 << 16).leak().as_bytes();
    let functions = (0..17).map(|shorter| Function {
        name: List::new(&long[shorter..]),
        parameters: List::new(&[]),
        result: kind::NOTHING,
        flags: 0,
        call: no_call,
    });
    let error = run(module_of(keep_all(functions.collect())), "").unwrap_err();
    assert!(
        error.contains("its names have more than 1048576 bytes together"),
        "{error}"
    );
}

#[test]
fn a_small_result_cannot_stand_for_more_than_any_memory_has() {
    unsafe extern "C" fn lists(_: *const Payload, result: *mut Returned) {
        let list = |items| interface::Data {
            kind: kind::LIST,
            payload: Payload { list: items },
        };
        let mut items = List::new(&[]);
        for _ in 0..50 {
            items = List::new(keep_all(vec![list(items), list(items)]));
        }
        // SAFETY: `neoc` passes a place for the result, and what is in it is there forever.
        unsafe {
            (*result).kind = kind::DATA;
            (*result).payload.data = keep_all(vec![list(items)]).as_ptr();
        }
    }

    unsafe extern "C" fn fails(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: as above, and the data is in a map there.
        unsafe {
            lists(arguments, result);
            let value = *(*result).payload.data;
            let name = List::new(b"lists");
            let map = List::new(keep_all(vec![NamedData { name, value }]));
            (*result).kind = kind::ERROR;
            (*result).payload.map = map;
        }
    }

    /// The same text over and over.
    unsafe extern "C" fn texts(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: as above, and the argument is a text.
        unsafe {
            let text = (*arguments).text;
            (*result).kind = kind::LIST_OF_TEXT;
            (*result).payload.texts = List::new(keep_all(vec![text; 1000]));
        }
    }

    let too_many = "the native module made more than 32768 values";
    let call =
        r#"local _, problem = pcall(native.f, string.rep("a", 10000)) error(tostring(problem), 0)"#;
    let error_of = |parameters, result, function| {
        run(module_with(b"f", parameters, result, function), call).unwrap_err()
    };
    let error = error_of(&[], kind::DATA, lists);
    assert!(error.contains(too_many), "{error}");
    let error = error_of(&[], kind::DATA, fails);
    assert!(error.contains(too_many), "{error}");
    let error = error_of(&[kind::TEXT], kind::LIST_OF_TEXT, texts);
    assert!(
        error.contains("the native module made more than 1048576 bytes of text"),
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
fn a_script_that_is_not_allowed_the_module_loads_no_library() {
    struct Refuse;

    impl Permissions for Refuse {
        fn is_allowed(&self, _: &str, _: Option<&str>) -> bool {
            false
        }

        fn ask(&self, module: &str, origin: Option<&str>, place: &str) -> Result<(), String> {
            let origin = origin.unwrap_or_default();
            Err(format!("no {module} from {origin} for {place}"))
        }
    }

    // Loading it would find a module that is refused for another reason.
    let module = module_with(b"f", &[99], kind::NOTHING, no_call);
    let error = run_with(Refuse, module, "").unwrap_err();
    assert_eq!(
        error,
        "main.luau:1: no pears from pears/native.luau for main.luau:1"
    );
}
