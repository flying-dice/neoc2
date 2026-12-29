//! The objects of libraries: who frees them, and what a library with them may say.

use std::{
    cell::RefCell,
    ffi::{c_int, c_void},
    io,
    path::{Path, PathBuf},
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::Duration,
};

use luau_sys::*;
use neoc_module::{
    Libraries, Methods, Object, ScriptObject,
    interface::{self, List, MOST_NAME_BYTES, Payload, Returned, flag, kind, v2},
};

use super::{TASK, keep, keep_all, no_call};
use crate::{
    Anything, Everything, Files, Limits, NativeLibrary, NativeModule, Vm, tests::ALLOCATIONS_LEFT,
};

/// The interface by which a test loads a library.
#[derive(Clone, Copy)]
enum Load {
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
    static NOTES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn vm_with(libraries: Vec<(&'static str, Load)>) -> Vm {
    let mut vm = Vm::new().unwrap();
    vm.add_require(Shop(libraries), &[TASK, REQUESTS], Everything)
        .unwrap();
    vm.offer(c"note", |text: &str| {
        NOTES.with_borrow_mut(|notes| notes.push(text.to_owned()));
    })
    .unwrap();
    vm
}

fn run_in(vm: &mut Vm, script: &str) -> Result<(), String> {
    let script = format!("local native = require('./native') {script}");
    vm.run(c"@main.luau", script.as_bytes())
}

/// With the second interface, in a VM of its own, which has ended when this returns.
fn run(libraries: Libraries, script: &str) -> Result<(), String> {
    run_in(
        &mut vm_with(vec![("native", Load::V2(libraries.v2))]),
        script,
    )
}

struct Shelf {
    fruit: Vec<String>,
    label: String,
    freed: &'static AtomicU32,
}

impl Shelf {
    fn open(freed: &'static AtomicU32) -> Object<Self> {
        Object::new(Self {
            fruit: Vec::new(),
            label: "pears ".repeat(1 << 14),
            freed,
        })
    }

    fn put(&mut self, fruit: &str) {
        self.fruit.push(fruit.to_owned());
    }

    fn count(&self) -> u64 {
        self.fruit.len() as u64
    }

    fn label(&self) -> &str {
        &self.label
    }
}

impl ScriptObject for Shelf {
    const NAME: &'static str = "Shelf";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("put", Self::put)
            .add("count", Self::count)
            .add("label", Self::label)
            .add("close", close)
            .add("crash", crash)
            .add("pour", pour)
    }
}

/// What was freed has another label, so that a text that was not copied in time would show it.
impl Drop for Shelf {
    fn drop(&mut self) {
        // SAFETY: a `!` is a character of one byte, as all of the label are.
        unsafe { self.label.as_bytes_mut().fill(b'!') };
        self.freed.fetch_add(1, Ordering::Relaxed);
    }
}

fn close(shelf: Object<Shelf>) -> Result<(), StillFull> {
    let shelf = shelf.into_inner();
    shelf.fruit.is_empty().then_some(()).ok_or(StillFull)
}

fn crash(_shelf: Object<Shelf>) {
    panic!("a bug");
}

fn pour(shelf: &mut Shelf, other: Object<Shelf>) {
    shelf.fruit.append(&mut other.into_inner().fruit);
}

fn together(one: &Shelf, other: &Shelf) -> u64 {
    one.count() + other.count()
}

fn look_and_change(_: &Shelf, _: &mut Shelf) {}
fn change_and_take(_: &mut Shelf, _: Object<Shelf>) {}
fn take_and_look(_: Object<Shelf>, _: &Shelf) {}
fn take_both(_: Object<Shelf>, _: Object<Shelf>) {}
fn take_with_a_number(_: Object<Shelf>, _: u32) {}

struct StillFull;

impl std::fmt::Display for StillFull {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the shelf is still full")
    }
}

impl neoc_module::ErrorCode for StillFull {
    fn code(&self) -> &str {
        "still_full"
    }
}

/// How often the objects of the libraries of one test were freed.
macro_rules! shelves {
    () => {{
        static FREED: AtomicU32 = AtomicU32::new(0);
        static MADE: OnceLock<Libraries> = OnceLock::new();
        let libraries = *MADE.get_or_init(|| {
            shelf_module()
                .function("open", || Shelf::open(&FREED))
                .function("freed", || FREED.load(Ordering::Relaxed))
                .into_libraries()
        });
        FREED.store(0, Ordering::Relaxed);
        (libraries, &FREED)
    }};
}

fn shelf_module() -> neoc_module::Module {
    neoc_module::Module::new()
        .function("together", together)
        .function("look_and_change", look_and_change)
        .function("change_and_take", change_and_take)
        .function("take_and_look", take_and_look)
        .function("take_both", take_both)
        .function("take_with_a_number", take_with_a_number)
}

#[test]
fn what_a_script_forgets_or_keeps_until_the_end_is_freed_once() {
    let (libraries, freed) = shelves!();
    run(
        libraries,
        r#"
        local kept = native.open()
        kept:put("pear")
        assert(typeof(kept) == "Shelf" and tostring(kept:count()) == "1")
        assert(not pcall(function() getmetatable(kept).__index.put = nil end))
        native.open()
        for _ = 1, 1000000 do
            if native.freed() > 0 then break end
            table.create(100)
        end
        assert(native.freed() == 1, native.freed())
        "#,
    )
    .unwrap();
    assert_eq!(freed.load(Ordering::Relaxed), 2);
}

#[test]
fn a_function_that_takes_an_object_frees_it_however_it_ends() {
    let (libraries, freed) = shelves!();
    run(
        libraries,
        r#"
        local function gone(shelf, by)
            local _, problem = pcall(shelf.count, shelf)
            assert(string.find(problem, `the Shelf is gone, '{by}' took it`, 1, true), problem)
        end
        local returns, fails, panics = native.open(), native.open(), native.open()
        returns:close()
        assert(native.freed() == 1)
        gone(returns, "close")
        fails:put("pear")
        local _, problem = pcall(fails.close, fails)
        assert(problem.code == "still_full", tostring(problem))
        assert(native.freed() == 2)
        gone(fails, "close")
        local _, problem = pcall(panics.crash, panics)
        assert(string.find(problem, "crash: a bug", 1, true), problem)
        assert(native.freed() == 3)
        gone(panics, "crash")
        "#,
    )
    .unwrap();
    assert_eq!(freed.load(Ordering::Relaxed), 3);
}

#[test]
fn a_function_of_this_program_can_take_an_object_too() {
    fn forget(_: Anything) {}
    let (libraries, freed) = shelves!();
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.offer(c"forget", forget).unwrap();
    run_in(
        &mut vm,
        r#"
        local shelf = native.open()
        forget(shelf)
        assert(native.freed() == 1)
        local _, problem = pcall(shelf.count, shelf)
        assert(string.find(problem, "the Shelf is gone, 'forget' took it", 1, true), problem)
        "#,
    )
    .unwrap();
    drop(vm);
    assert_eq!(freed.load(Ordering::Relaxed), 1);
}

#[test]
fn a_wrong_argument_beside_a_taken_one_frees_nothing() {
    let (libraries, freed) = shelves!();
    run(
        libraries,
        r##"
        local shelf, other = native.open(), native.open()
        for expected, wrong in {
            ["invalid argument #2 to 'take_with_a_number'"] = { native.take_with_a_number, shelf, -1 },
            ["missing argument #2 to 'take_with_a_number'"] = { native.take_with_a_number, shelf },
            ["invalid argument #2 to 'pour'"] = { shelf.pour, shelf, {} },
            ["invalid argument #1 to 'pour'"] = { shelf.pour, 5, other },
        } do
            local _, problem = pcall(table.unpack(wrong))
            assert(string.find(problem, expected, 1, true), problem)
        end
        assert(native.freed() == 0)
        assert(tostring(shelf:count()) == "0" and tostring(other:count()) == "0")
        "##,
    )
    .unwrap();
    assert_eq!(freed.load(Ordering::Relaxed), 2);
}

#[test]
fn one_call_can_only_read_an_object_twice() {
    let (libraries, freed) = shelves!();
    run(
        libraries,
        r#"
        local shelf = native.open()
        shelf:put("pear")
        assert(tostring(native.together(shelf, shelf)) == "2")
        for _, call in { native.look_and_change, native.change_and_take, native.take_and_look, native.take_both, shelf.pour } do
            local _, problem = pcall(call, shelf, shelf)
            assert(string.find(problem, "invalid argument #2", 1, true), problem)
            assert(string.find(problem, "this call uses the Shelf already", 1, true), problem)
        end
        assert(native.freed() == 0 and tostring(shelf:count()) == "1")
        "#,
    )
    .unwrap();
    assert_eq!(freed.load(Ordering::Relaxed), 1);
}

#[test]
fn a_type_is_the_same_only_within_one_library() {
    let (libraries, freed) = shelves!();
    static OTHER: OnceLock<Libraries> = OnceLock::new();
    static OTHER_FREED: AtomicU32 = AtomicU32::new(0);
    let other = *OTHER.get_or_init(|| {
        shelf_module()
            .function("open", || Shelf::open(&OTHER_FREED))
            .into_libraries()
    });
    let mut vm = vm_with(vec![
        ("native", Load::V2(libraries.v2)),
        ("other", Load::V2(other.v2)),
    ]);
    run_in(
        &mut vm,
        r#"
        local theirs = require('./other').open()
        assert(typeof(theirs) == "Shelf")
        for _, call in { native.together, native.take_both } do
            local _, problem = pcall(call, theirs, native.open())
            assert(string.find(problem, "invalid argument #1", 1, true), problem)
        end
        "#,
    )
    .unwrap();
    drop(vm);
    assert_eq!(freed.load(Ordering::Relaxed), 2);
    assert_eq!(OTHER_FREED.load(Ordering::Relaxed), 1);
}

/// Valgrind sees what leaks, and what is freed twice.
#[test]
fn an_object_without_memory_for_its_handle_is_freed() {
    static FREED: AtomicU32 = AtomicU32::new(0);
    static MADE: AtomicU32 = AtomicU32::new(0);
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        shelf_module()
            .function("open_without_memory", || {
                MADE.fetch_add(1, Ordering::Relaxed);
                ALLOCATIONS_LEFT.set(Some(0));
                Shelf::open(&FREED)
            })
            .function("refuse_no_more", || ALLOCATIONS_LEFT.set(None))
            .into_libraries()
    });
    run(
        libraries,
        r#"
        local kept, refused = {}, 0
        for n = 1, 2000 do
            local ok, result = pcall(native.open_without_memory)
            native.refuse_no_more()
            if ok then
                kept[n] = result
            else
                assert(result == "not enough memory", result)
                refused += 1
            end
        end
        assert(refused > 5, refused)
        "#,
    )
    .unwrap();
    assert_eq!(MADE.load(Ordering::Relaxed), 2000);
    assert_eq!(FREED.load(Ordering::Relaxed), 2000);
}

/// Only the call has the object, and Luau collects as much as it can while it makes the text.
#[test]
fn a_text_in_an_object_is_copied_before_the_object_is_freed() {
    // As in `lua.h`.
    const LUA_GCSETGOAL: c_int = 7;
    const LUA_GCSETSTEPMUL: c_int = 8;
    const LUA_GCSETSTEPSIZE: c_int = 9;

    let (libraries, freed) = shelves!();
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.register(c"collect_at_each_step", |state| {
        // SAFETY: these only set numbers.
        unsafe {
            lua_gc(state.as_raw(), LUA_GCSETGOAL, 100);
            lua_gc(state.as_raw(), LUA_GCSETSTEPMUL, 1_000_000);
            lua_gc(state.as_raw(), LUA_GCSETSTEPSIZE, 1);
        }
        state.return_nothing()
    })
    .unwrap();
    run_in(
        &mut vm,
        r#"
        collect_at_each_step()
        local whole = string.rep("pears ", 16384)
        for _ = 1, 100 do
            assert(native.open():label() == whole)
        end
        assert(native.freed() > 0)
        "#,
    )
    .unwrap();
    drop(vm);
    assert_eq!(freed.load(Ordering::Relaxed), 100);
}

#[test]
fn a_call_on_an_object_gets_to_its_end_before_a_limit_stops_the_script() {
    static FREED: AtomicU32 = AtomicU32::new(0);
    static DONE: AtomicU32 = AtomicU32::new(0);
    /// Longer than each limit below.
    fn take_a_while(shelf: &mut Shelf) {
        thread::sleep(Duration::from_millis(1500));
        shelf.put("pear");
        DONE.fetch_add(1, Ordering::Relaxed);
    }
    fn label_after_a_while(shelf: &Shelf) -> &str {
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(FREED.load(Ordering::Relaxed), 0);
        DONE.fetch_add(1, Ordering::Relaxed);
        shelf.label()
    }
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        shelf_module()
            .function("open", || Shelf::open(&FREED))
            .function("change", take_a_while)
            .function("text", label_after_a_while)
            .into_libraries()
    });
    let limit = Some(Duration::from_secs(1));
    let script_limit = Limits {
        time: limit,
        ..Limits::default()
    };
    let request_limit = Limits {
        request: limit,
        ..Limits::default()
    };
    let in_a_request = |call| {
        format!(
            "local requests = require('@neoc/requests')
            requests.spawn(function() native.{call}(native.open()) note('on') end, function() note('stopped') end)"
        )
    };
    for (limits, script, stopped) in [
        (
            script_limit,
            "native.change(native.open())".to_owned(),
            None,
        ),
        (request_limit, in_a_request("change"), Some("stopped")),
        (request_limit, in_a_request("text"), Some("stopped")),
    ] {
        FREED.store(0, Ordering::Relaxed);
        DONE.store(0, Ordering::Relaxed);
        NOTES.take();
        let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
        vm.limit(limits);
        let result = run_in(&mut vm, &script);
        match stopped {
            None => {
                let error = result.unwrap_err();
                assert!(error.contains("longer than its limit of 1s"), "{error}");
            }
            Some(note) => {
                result.unwrap();
                assert_eq!(NOTES.take(), [note], "{script}");
            }
        }
        assert_eq!(DONE.load(Ordering::Relaxed), 1, "{script}");
        drop(vm);
        assert_eq!(FREED.load(Ordering::Relaxed), 1, "{script}");
    }
}

#[test]
fn a_panic_while_an_object_is_freed_does_not_end_the_script() {
    static FREED: AtomicU32 = AtomicU32::new(0);
    struct Fragile;
    impl Drop for Fragile {
        fn drop(&mut self) {
            FREED.fetch_add(1, Ordering::Relaxed);
            panic!("it broke");
        }
    }
    impl ScriptObject for Fragile {
        const NAME: &'static str = "Fragile";
    }
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        neoc_module::Module::new()
            .function("open", || Object::new(Fragile))
            .function("freed", || FREED.load(Ordering::Relaxed))
            .into_libraries()
    });
    run(
        libraries,
        r#"
        native.open()
        local kept = native.open()
        for _ = 1, 1000000 do
            if native.freed() > 0 then break end
            table.create(100)
        end
        assert(native.freed() == 1, native.freed())
        "#,
    )
    .unwrap();
    assert_eq!(FREED.load(Ordering::Relaxed), 2);
}

#[test]
fn the_v1_part_of_a_library_with_objects_is_refused() {
    let (libraries, _) = shelves!();
    let mut vm = vm_with(vec![("native", Load::V1(libraries.v1))]);
    let error = run_in(&mut vm, "").unwrap_err();
    assert!(
        error.ends_with("'together' needs a newer version of neoc"),
        "{error}"
    );
    static OPENS: OnceLock<Libraries> = OnceLock::new();
    let opens = *OPENS.get_or_init(|| {
        static FREED: AtomicU32 = AtomicU32::new(0);
        neoc_module::Module::new()
            .function("open", || Shelf::open(&FREED))
            .into_libraries()
    });
    let mut vm = vm_with(vec![("native", Load::V1(opens.v1))]);
    let error = run_in(&mut vm, "").unwrap_err();
    assert!(
        error.ends_with("'open' needs a newer version of neoc"),
        "{error}"
    );
}

#[test]
fn a_library_without_objects_works_by_both_interfaces() {
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        fn first_word(text: &str) -> &str {
            text.split(' ').next().unwrap_or_default()
        }
        neoc_module::Module::new()
            .function("first_word", first_word)
            .module(
                "later",
                neoc_module::Module::new().function_on_thread("first_word", first_word),
            )
            .into_libraries()
    });
    for library in [Load::V1(libraries.v1), Load::V2(libraries.v2)] {
        let mut vm = vm_with(vec![("native", library)]);
        let script = "assert(native.first_word('green pears') == 'green')
            assert(native.later.first_word('ripe plums') == 'ripe')";
        run_in(&mut vm, script).unwrap();
    }
}

unsafe extern "C" fn never_freed(_: *mut c_void) {
    unreachable!("there is no object to free")
}

fn value(kind: u32, object: u32) -> v2::Value {
    v2::Value { kind, object }
}

/// A function `f` with this signature.
fn function_of(
    parameters: &'static [v2::Value],
    result: v2::Value,
    flags: u32,
    call: interface::Call,
) -> v2::Function {
    v2::Function {
        name: List::new(b"f"),
        parameters: List::new(parameters),
        result,
        flags,
        call,
    }
}

fn type_of(name: &'static [u8], methods: &'static [v2::Function], flags: u32) -> v2::ObjectType {
    v2::ObjectType {
        name: List::new(name),
        methods: List::new(methods),
        flags,
        free: never_freed,
    }
}

fn library_of(functions: Vec<v2::Function>, types: Vec<v2::ObjectType>) -> &'static v2::Library {
    keep(v2::Library {
        module: v2::Module {
            name: List::new(b""),
            functions: List::new(keep_all(functions)),
            modules: List::new(&[]),
        },
        types: List::new(keep_all(types)),
    })
}

/// The error of loading it.
fn refused(library: &'static v2::Library) -> String {
    // SAFETY: it is as the interface says, apart from what must be refused.
    let result = unsafe { NativeModule::new_v2(library) };
    result.err().expect("it is refused")
}

#[test]
fn a_null_object_is_an_error() {
    unsafe extern "C" fn null(_: *const Payload, result: *mut Returned) {
        // SAFETY: `neoc` passes a place for the result.
        unsafe {
            (*result).kind = kind::OBJECT;
            (*result).payload.object = ptr::null_mut();
        }
    }
    let function = function_of(&[], value(kind::OBJECT, 0), 0, null);
    let library = library_of(vec![function], vec![type_of(b"Shelf", &[], 0)]);
    let mut vm = vm_with(vec![("native", Load::V2(library))]);
    let error = run_in(&mut vm, "native.f()").unwrap_err();
    assert!(
        error.ends_with("'f' did not return what its module says"),
        "{error}"
    );
}

#[test]
fn what_this_program_does_not_know_in_a_library_with_objects_is_refused() {
    let none = value(kind::NOTHING, 0);
    let shelf = || type_of(b"Shelf", &[], 0);
    let newer = "'f' needs a newer version of neoc";
    let with = |function| library_of(vec![function], vec![shelf()]);
    for (parameters, result, flags) in [
        (&[value(99, 0)][..], none, 0),
        (&[], value(99, 0), 0),
        (&[], value(kind::OBJECT_TO_CHANGE, 0), 0),
        (&[], value(kind::OBJECT_TO_TAKE, 0), 0),
        (&[value(kind::LIST_OF_TEXT, 0)], none, 0),
        (&[value(kind::F64, 1)], none, 0),
        (&[], value(kind::F64, 1), 0),
        (&[], none, 2),
    ] {
        let parameters = keep_all(parameters.to_vec());
        let function = function_of(parameters, result, flags, no_call);
        assert_eq!(refused(with(function)), newer);
        let with_receiver = [&[value(kind::OBJECT, 0)][..], parameters].concat();
        let method = function_of(keep_all(with_receiver), result, flags, no_call);
        let methods = keep_all(vec![method]);
        let library = library_of(Vec::new(), vec![type_of(b"Shelf", methods, 0)]);
        assert_eq!(refused(library), newer);
    }
    let flagged = library_of(Vec::new(), vec![type_of(b"Shelf", &[], 1)]);
    assert_eq!(refused(flagged), "'Shelf' needs a newer version of neoc");
}

#[test]
fn an_object_of_a_type_that_the_library_does_not_have_is_refused() {
    let missing = "'f' has an object of a type that its module does not have";
    for (parameters, result) in [
        (&[value(kind::OBJECT, 1)][..], value(kind::NOTHING, 0)),
        (&[], value(kind::OBJECT, 1)),
    ] {
        let function = function_of(keep_all(parameters.to_vec()), result, 0, no_call);
        let library = library_of(vec![function], vec![type_of(b"Shelf", &[], 0)]);
        assert_eq!(refused(library), missing);
    }
}

#[test]
fn a_function_on_another_thread_cannot_have_objects() {
    let none = value(kind::NOTHING, 0);
    for (parameters, result) in [
        (&[value(kind::OBJECT, 0)][..], none),
        (&[value(kind::OBJECT_TO_CHANGE, 0)], none),
        (&[value(kind::OBJECT_TO_TAKE, 0)], none),
        (&[], value(kind::OBJECT, 0)),
    ] {
        let parameters = keep_all(parameters.to_vec());
        let function = function_of(parameters, result, flag::ON_THREAD, no_call);
        let library = library_of(vec![function], vec![type_of(b"Shelf", &[], 0)]);
        assert_eq!(
            refused(library),
            "'f' is to run on another thread with an object, but objects stay on the thread of the script"
        );
    }
}

#[test]
fn types_and_methods_count_as_names_and_functions_do() {
    for name in [&b"\xff"[..], b"a\0b"] {
        let library = library_of(Vec::new(), vec![type_of(name, &[], 0)]);
        assert_eq!(
            refused(library),
            "a name in it is not UTF-8 or has a zero byte"
        );
    }
    let long = vec![b'x'; MOST_NAME_BYTES / 2 + 1].leak();
    let types = vec![type_of(long, &[], 0), type_of(long, &[], 0)];
    let error = refused(library_of(Vec::new(), types));
    assert!(
        error.contains("its names have more than 1048576 bytes"),
        "{error}"
    );

    let receiver: &[v2::Value] = keep_all(vec![value(kind::OBJECT, 0)]);
    let method = || function_of(receiver, value(kind::NOTHING, 0), 0, no_call);
    let methods = keep_all((0..65_535).map(|_| method()).collect());
    let library = library_of(Vec::new(), vec![type_of(b"Shelf", methods, 0)]);
    assert!(refused(library).contains("it has more than 65536 functions and modules"));
    let fits = library_of(Vec::new(), vec![type_of(b"Shelf", &methods[1..], 0)]);
    // SAFETY: as in `refused`.
    assert!(unsafe { NativeModule::new_v2(fits) }.is_ok());
}

#[test]
fn a_method_takes_an_object_of_its_type_first() {
    let none = value(kind::NOTHING, 0);
    let library = |parameters: Vec<v2::Value>| {
        let methods = keep_all(vec![function_of(keep_all(parameters), none, 0, no_call)]);
        let types = vec![type_of(b"Rack", &[], 0), type_of(b"Shelf", methods, 0)];
        library_of(Vec::new(), types)
    };
    let shelf = value(kind::OBJECT, 1);
    for parameters in [
        Vec::new(),
        vec![value(kind::F64, 0), shelf],
        vec![value(kind::OBJECT, 0), shelf],
    ] {
        assert_eq!(
            refused(library(parameters)),
            "the method 'f' of 'Shelf' does not take its object first"
        );
    }
    assert_eq!(
        refused(library(vec![value(99, 0)])),
        "'f' needs a newer version of neoc"
    );
    for kind in [kind::OBJECT, kind::OBJECT_TO_CHANGE, kind::OBJECT_TO_TAKE] {
        // SAFETY: as in `refused`.
        let loaded = unsafe { NativeModule::new_v2(library(vec![value(kind, 1)])) };
        assert!(loaded.is_ok());
    }
}
