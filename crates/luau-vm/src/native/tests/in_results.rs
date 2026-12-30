//! Objects among several results: in which order scripts get them, that each is freed once, and what `neoc` refuses.

use std::{
    ffi::c_void,
    ptr,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use neoc_module::{
    Anything, Data, ErrorCode, Libraries, Methods, Module, Object, ScriptObject,
    interface::{
        self, List, NamedData, Payload, Returned, flag,
        kind::{self, ALL_CAN_BE_MISSING, LISTED, several},
        v2,
    },
};

use super::{
    keep, keep_all, module_of,
    objects::{library_of, value},
    shop::{Load, run, run_in, vm_with},
};
use crate::{NativeModule, tests::ALLOCATIONS_LEFT};

/// An end of a pipe, which counts when it is freed.
struct End {
    name: &'static str,
    freed: &'static AtomicU32,
}

impl End {
    fn name(&self) -> &str {
        self.name
    }
}

impl Drop for End {
    fn drop(&mut self) {
        self.freed.fetch_add(1, Ordering::Relaxed);
    }
}

fn close(end: Object<End>) {
    drop(end);
}

impl ScriptObject for End {
    const NAME: &'static str = "End";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("name", Self::name).add("close", close)
    }
}

/// Another type, so that a handle of the wrong one would show.
struct Count {
    number: u32,
    freed: &'static AtomicU32,
}

impl Count {
    fn number(&self) -> u32 {
        self.number
    }
}

impl Drop for Count {
    fn drop(&mut self) {
        self.freed.fetch_add(1, Ordering::Relaxed);
    }
}

impl ScriptObject for Count {
    const NAME: &'static str = "Count";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("number", Self::number)
    }
}

struct Broken;

impl std::fmt::Display for Broken {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the pipe is broken")
    }
}

impl ErrorCode for Broken {
    fn code(&self) -> &str {
        "broken"
    }
}

fn too_deep() -> Data {
    (0..=interface::DEEPEST_DATA).fold(Data::Nothing, |data, _| Data::List(vec![data]))
}

static FREED: AtomicU32 = AtomicU32::new(0);
static MADE: AtomicU32 = AtomicU32::new(0);

fn end(name: &'static str) -> Object<End> {
    MADE.fetch_add(1, Ordering::Relaxed);
    Object::new(End {
        name,
        freed: &FREED,
    })
}

fn count(number: u32) -> Object<Count> {
    MADE.fetch_add(1, Ordering::Relaxed);
    Object::new(Count {
        number,
        freed: &FREED,
    })
}

/// What the library of these tests has. They get it from [`ends`].
fn module() -> Module {
    Module::new()
        .function("pipe", || (end("reader"), end("writer")))
        .function("counted", |number: u32| {
            (count(number), "pears".to_owned(), end("reader"), number)
        })
        .function("eight", || {
            (
                1_u32,
                end("two"),
                3.0,
                Some(count(4)),
                None::<Object<End>>,
                "six".to_owned(),
                count(7),
                8_u64,
            )
        })
        .function("maybe", |first: bool, second: bool| {
            (first.then(|| end("first")), second.then(|| count(2)))
        })
        .function("all_or_none", |there: bool| {
            there.then(|| (end("reader"), 2_u32))
        })
        .function("fails", |fail: bool| {
            let both = (end("reader"), end("writer"));
            if fail { Err(Broken) } else { Ok(both) }
        })
        .function("panics", || -> (Object<End>, Object<End>) {
            let _reader = end("reader");
            panic!("a bug")
        })
        .function("too_deep", || (end("reader"), too_deep(), end("writer")))
        .function("too_large_after", || (end("reader"), usize::MAX, count(1)))
        .function("too_large_before", || {
            (usize::MAX, end("reader"), end("writer"))
        })
        .function("without_memory", || {
            ALLOCATIONS_LEFT.set(Some(0));
            (end("reader"), count(1), end("writer"))
        })
        .function("refuse_no_more", || ALLOCATIONS_LEFT.set(None))
        .function("take", |_: Anything| {})
        .function("freed", || FREED.load(Ordering::Relaxed))
}

/// The one library of these tests, with its counts from zero. All tests share both, and the counts say how many of the
/// objects that it made are freed, so the guard lets one test at a time use it.
fn ends() -> (Libraries, std::sync::MutexGuard<'static, ()>) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let libraries = *LIBRARIES.get_or_init(|| module().into_libraries());
    FREED.store(0, Ordering::Relaxed);
    MADE.store(0, Ordering::Relaxed);
    (libraries, guard)
}

fn all_freed(made: u32) {
    assert_eq!(MADE.load(Ordering::Relaxed), made);
    assert_eq!(FREED.load(Ordering::Relaxed), made);
}

#[test]
fn objects_among_several_results_come_in_their_order_with_their_types() {
    let (libraries, _guard) = ends();
    run(
        libraries,
        r##"
        local reader, writer = native.pipe()
        assert(select("#", native.pipe()) == 2)
        assert(typeof(reader) == "End" and reader:name() == "reader" and writer:name() == "writer")

        local count, pears, reader, number = native.counted(5)
        assert(typeof(count) == "Count" and count:number() == 5 and pears == "pears")
        assert(reader:name() == "reader" and number == 5 and select("#", native.counted(5)) == 4)

        assert(select("#", native.eight()) == 8)
        local one, two, three, four, five, six, seven, eight = native.eight()
        assert(one == 1 and two:name() == "two" and three == 3 and four:number() == 4)
        assert(five == nil and six == "six" and seven:number() == 7 and tostring(eight) == "8")
        "##,
    )
    .unwrap();
    all_freed(2 * 2 + 2 * 2 + 2 * 3);
}

#[test]
fn an_object_among_results_can_be_taken_as_any_value() {
    let (libraries, _guard) = ends();
    run(
        libraries,
        r#"
        local reader, writer = native.pipe()
        native.take(reader)
        assert(native.freed() == 1)
        local ok, problem = pcall(reader.name, reader)
        assert(not ok and string.find(problem, "the End is gone, 'take' took it", 1, true), problem)
        assert(writer:name() == "writer" and native.freed() == 1)
        "#,
    )
    .unwrap();
    all_freed(2);
}

#[test]
fn optional_objects_among_several_results_can_be_nil_and_all_missing_is_one_nil() {
    let (libraries, _guard) = ends();
    run(
        libraries,
        r##"
        for _, case in { { false, false }, { true, false }, { false, true }, { true, true } } do
            local first, second = native.maybe(case[1], case[2])
            assert(select("#", native.maybe(case[1], case[2])) == 2)
            assert((first ~= nil) == case[1] and (second ~= nil) == case[2])
            assert(first == nil or first:name() == "first")
            assert(second == nil or second:number() == 2)
        end
        local reader, number = native.all_or_none(true)
        assert(reader:name() == "reader" and number == 2)
        assert(select("#", native.all_or_none(false)) == 1 and native.all_or_none(false) == nil)
        "##,
    )
    .unwrap();
    // Each call of `maybe` in the loop is there twice.
    all_freed(2 * 4 + 1);
}

#[test]
fn each_object_among_results_is_freed_once_however_it_goes() {
    let (libraries, _guard) = ends();
    // Both dropped, then collected.
    run(
        libraries,
        r#"
        native.pipe()
        for _ = 1, 1000000 do
            if native.freed() == 2 then break end
            table.create(100)
        end
        assert(native.freed() == 2, native.freed())
        "#,
    )
    .unwrap();
    all_freed(2);
    // One closed, the other still works, and goes with the VM.
    for script in [
        r#"
        local reader, writer = native.pipe()
        reader:close()
        assert(native.freed() == 1 and writer:name() == "writer")
        assert(not pcall(reader.name, reader))
        "#,
        r#"
        local reader, writer = native.pipe()
        writer:close()
        assert(native.freed() == 1 and reader:name() == "reader")
        "#,
        "local reader, writer = native.pipe() assert(native.freed() == 0)",
    ] {
        MADE.store(0, Ordering::Relaxed);
        FREED.store(0, Ordering::Relaxed);
        run(libraries, script).unwrap();
        all_freed(2);
    }
}

#[test]
fn an_error_and_a_panic_leave_nothing_of_the_objects_to_neoc() {
    let (libraries, _guard) = ends();
    run(
        libraries,
        r##"
        local is_ok, problem = pcall(native.fails, true)
        assert(not is_ok and problem.code == "broken", tostring(problem))
        assert(native.freed() == 2)
        for expected, call in {
            ["panics: a bug"] = native.panics,
            ["too_deep: "] = native.too_deep,
        } do
            local is_ok, problem = pcall(call)
            assert(not is_ok and string.find(problem, expected, 1, true), problem)
        end
        assert(native.freed() == 5, native.freed())
        local reader, writer = native.fails(false)
        assert(reader:name() == "reader" and writer:name() == "writer")
        "##,
    )
    .unwrap();
    all_freed(7);
}

#[test]
fn a_value_that_raises_leaves_the_other_objects_freed_once() {
    let (libraries, _guard) = ends();
    run(
        libraries,
        r##"
        for _, call in { native.too_large_after, native.too_large_before } do
            local is_ok, problem = pcall(call)
            assert(not is_ok and string.find(problem, "beyond 2^53", 1, true), problem)
        end
        "##,
    )
    .unwrap();
    // After the script, as the first object has a handle, which the VM frees.
    all_freed(4);
}

/// Valgrind sees what leaks, and what is freed twice.
#[test]
fn objects_without_memory_for_their_handles_are_freed_once() {
    let (libraries, _guard) = ends();
    run(
        libraries,
        r#"
        local kept, refused = {}, 0
        for n = 1, 2000 do
            local ok, one, two, three = pcall(native.without_memory)
            native.refuse_no_more()
            if ok then
                kept[n] = { one, two, three }
            else
                assert(one == "not enough memory", one)
                refused += 1
            end
        end
        assert(refused > 5, refused)
        "#,
    )
    .unwrap();
    all_freed(3 * 2000);
}

/// The objects of the raw libraries, by their numbers: how often each was freed.
static RAW_FREED: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

/// An object of a raw library, which is the number of its count. Valgrind sees if it is not freed.
fn raw(number: usize) -> *mut c_void {
    Box::into_raw(Box::new(number)).cast()
}

unsafe extern "C" fn free_raw(object: *mut c_void) {
    // SAFETY: `raw` has made it, and this is the only call for it.
    let number = unsafe { Box::from_raw(object.cast::<usize>()) };
    RAW_FREED[*number].fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn free_values(owner: *mut c_void) {
    // SAFETY: `values` has made it, and this is the only call.
    drop(unsafe { Box::from_raw(owner.cast::<Vec<Payload>>()) });
}

/// Fills in a result with these values, which `free` frees without their objects.
///
/// # Safety
/// `result` must be room for a result.
unsafe fn give_values(result: *mut Returned, kind: u32, values: Vec<Payload>) {
    let values = Box::new(values);
    let several = values.as_ptr();
    // SAFETY: as above.
    unsafe {
        result.write(Returned {
            kind,
            payload: Payload { several },
            free: Some(free_values),
            owner: Box::into_raw(values).cast(),
        });
    }
}

fn object(pointer: *mut c_void) -> Payload {
    Payload { object: pointer }
}

fn number(unsigned: u64) -> Payload {
    Payload { unsigned }
}

const PAIR: u32 = several(&[kind::OBJECT, kind::OBJECT], false);
const AROUND: u32 = several(&[kind::OBJECT, kind::USIZE, kind::OBJECT], false);
const BEHIND: u32 = several(&[kind::OBJECT, kind::USIZE], false);
const CAN_BE_MISSING: u32 = several(&[kind::OBJECT, kind::OBJECT], true);

/// What its argument asks for, for a function with [`AROUND`], [`BEHIND`], [`PAIR`] or [`CAN_BE_MISSING`].
unsafe extern "C" fn give_raw(arguments: *const Payload, result: *mut Returned) {
    let too_large = number(u64::MAX);
    // SAFETY: called with one `u32` and room for a result.
    unsafe {
        let (kind, values) = match (*arguments).unsigned {
            0 => (PAIR, vec![object(ptr::null_mut()), object(raw(1))]),
            1 => (PAIR, vec![object(raw(0)), object(ptr::null_mut())]),
            2 => (AROUND, vec![object(raw(0)), too_large, object(raw(1))]),
            3 => (BEHIND, vec![object(raw(0)), too_large]),
            4 => (
                AROUND,
                vec![object(ptr::null_mut()), number(1), object(raw(1))],
            ),
            5 => (kind::NOTHING, Vec::new()),
            6 => {
                let null = Payload {
                    several: ptr::null(),
                };
                result.write(Returned {
                    kind: PAIR,
                    payload: null,
                    free: None,
                    owner: ptr::null_mut(),
                });
                return;
            }
            // The library frees what it made before it fails.
            7 => {
                free_raw(raw(0));
                let fields: &[NamedData] = &[];
                result.write(Returned {
                    kind: kind::ERROR,
                    payload: Payload {
                        map: List::new(fields),
                    },
                    free: None,
                    owner: ptr::null_mut(),
                });
                return;
            }
            _ => {
                free_raw(raw(0));
                result.write(Returned {
                    kind: kind::PANIC,
                    payload: Payload {
                        text: List::new(b"a bug"),
                    },
                    free: None,
                    owner: ptr::null_mut(),
                });
                return;
            }
        };
        give_values(result, kind, values);
    }
}

fn counted_type(name: &'static [u8], free: unsafe extern "C" fn(*mut c_void)) -> v2::ObjectType {
    v2::ObjectType {
        name: List::new(name),
        methods: List::new(&[]),
        flags: 0,
        free,
    }
}

/// A function `f` with these parameters, and these values behind them.
fn listed_function(
    parameters: &[v2::Value],
    values: &[v2::Value],
    result: v2::Value,
    flags: u32,
    call: interface::Call,
) -> v2::Function {
    let all = keep_all(parameters.iter().chain(values).copied().collect());
    v2::Function {
        name: List::new(b"f"),
        parameters: List {
            first: all.as_ptr(),
            count: parameters.len(),
        },
        result,
        flags,
        call,
    }
}

/// The argument of [`give_raw`], what the function says, its values, the error of the script, and how often each of the two
/// objects is then freed.
type Case<'a> = (u32, u32, &'a [v2::Value], Option<&'a str>, [u32; 2]);

#[test]
fn a_result_that_cannot_be_given_frees_its_objects_once() {
    let mismatch = "'f' did not return what its module says";
    let of = |kind| value(kind, 0);
    let pair = [of(kind::OBJECT), of(kind::OBJECT)];
    let around = [of(kind::OBJECT), of(kind::USIZE), of(kind::OBJECT)];
    let behind = [of(kind::OBJECT), of(kind::USIZE)];
    let beyond = "beyond 2^53";
    let cases: [Case<'_>; 9] = [
        (0, PAIR, &pair, Some(mismatch), [0, 1]),
        (1, PAIR, &pair, Some(mismatch), [1, 0]),
        (2, AROUND, &around, Some(beyond), [1, 1]),
        (3, BEHIND, &behind, Some(beyond), [1, 0]),
        (4, AROUND, &around, Some(mismatch), [0, 1]),
        (5, CAN_BE_MISSING, &pair, None, [0, 0]),
        (6, PAIR, &pair, Some(mismatch), [0, 0]),
        (7, PAIR, &pair, Some(""), [1, 0]),
        (8, PAIR, &pair, Some("a bug"), [1, 0]),
    ];
    for (case, declared, values, error, freed) in cases {
        let parameters = [of(kind::U32)];
        let function = listed_function(&parameters, values, of(declared), 0, give_raw);
        let library = library_of(vec![function], vec![counted_type(b"End", free_raw)]);
        for count in &RAW_FREED {
            count.store(0, Ordering::Relaxed);
        }
        let script = match error {
            Some(error) => format!(
                "local is_ok, problem = pcall(native.f, {case})
                assert(not is_ok and string.find(tostring(problem), \"{error}\", 1, true), tostring(problem))"
            ),
            None => format!("assert(select('#', native.f({case})) == 1 and native.f({case}) == nil)"),
        };
        run_in(&mut vm_with(vec![("native", Load::V2(library))]), &script).unwrap();
        let counts = RAW_FREED
            .each_ref()
            .map(|count| count.load(Ordering::Relaxed));
        assert_eq!(counts, freed, "case {case}");
    }
}

static CALLS: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn counted_call(_: *const Payload, _: *mut Returned) {
    CALLS.fetch_add(1, Ordering::Relaxed);
}

/// The error of loading it, whose function is then never called.
fn refused(library: Load) -> String {
    let error = run_in(&mut vm_with(vec![("native", library)]), "native.f()").unwrap_err();
    assert_eq!(CALLS.load(Ordering::Relaxed), 0);
    error
}

fn refused_v2(values: &[v2::Value], result: v2::Value, flags: u32) -> String {
    let function = listed_function(&[], values, result, flags, counted_call);
    let library = library_of(vec![function], vec![counted_type(b"End", free_raw)]);
    refused(Load::V2(library))
}

#[test]
fn what_this_program_does_not_take_among_results_is_refused() {
    let plain = |kind| value(kind, 0);
    let object = plain(kind::OBJECT);
    let number = plain(kind::F64);
    let pair = plain(PAIR);
    let newer = "'f' needs a newer version of neoc";
    // The kinds in the first interface, which has no objects.
    for values in [
        [kind::OBJECT, kind::F64],
        [kind::OPTIONAL_OBJECT, kind::F64],
    ] {
        let kinds = keep_all(values.to_vec());
        let functions = keep([interface::Function {
            name: List::new(b"f"),
            parameters: List {
                first: kinds.as_ptr(),
                count: 0,
            },
            result: LISTED | 2,
            flags: 0,
            call: counted_call,
        }]);
        assert!(refused(Load::V1(module_of(functions))).contains(newer));
    }
    let error = refused_v2(&[object, value(kind::OBJECT, 1)], pair, 0);
    assert!(
        error.ends_with("'f' has an object of a type that its module does not have"),
        "{error}"
    );
    // Listed without an object.
    for values in [&[number, number][..], &[number, number, number]] {
        let result = plain(LISTED | values.len() as u32);
        assert!(refused_v2(values, result, 0).contains(newer));
        let result = plain(LISTED | ALL_CAN_BE_MISSING | values.len() as u32);
        assert!(refused_v2(values, result, 0).contains(newer));
    }
    // An object in the compact form.
    for result in [
        kind::OBJECT | kind::F64 << 8,
        kind::F64 | kind::OPTIONAL_OBJECT << 8,
    ] {
        assert!(refused_v2(&[], plain(result), 0).contains(newer));
    }
    // A type for a kind that has none, also for the result itself.
    assert!(refused_v2(&[object, value(kind::F64, 1)], pair, 0).contains(newer));
    assert!(refused_v2(&[object, object], value(PAIR, 1), 0).contains(newer));
    // What only an argument can be.
    for kind in [
        kind::OBJECT_TO_CHANGE,
        kind::OBJECT_TO_TAKE,
        kind::KEY,
        kind::ANYTHING,
    ] {
        for values in [[object, plain(kind)], [plain(kind), object]] {
            assert!(refused_v2(&values, pair, 0).contains(newer), "{kind}");
        }
        let four = [object, number, number, plain(kind)];
        assert!(
            refused_v2(&four, plain(LISTED | 4), 0).contains(newer),
            "{kind}"
        );
        for compact in [kind | kind::F64 << 8, kind::F64 | kind << 8] {
            assert!(refused_v2(&[], plain(compact), 0).contains(newer), "{kind}");
        }
    }
    let error = refused_v2(&[object, object], pair, flag::ON_THREAD);
    assert!(
        error.ends_with(
            "'f' is to run on another thread with an object, but objects stay on the thread of the script"
        ),
        "{error}"
    );
}

#[test]
fn an_iterator_among_results_is_refused() {
    let next = listed_function(
        &[value(kind::OBJECT_TO_CHANGE, 1)],
        &[],
        value(kind::F64, 0),
        flag::NEXT,
        counted_call,
    );
    let iterator = v2::ObjectType {
        methods: List::new(keep_all(vec![next])),
        ..counted_type(b"Iterator", free_raw)
    };
    let values = [value(kind::OBJECT, 1), value(kind::OBJECT, 0)];
    let function = listed_function(&[], &values, value(PAIR, 0), 0, counted_call);
    let types = vec![counted_type(b"End", free_raw), iterator];
    // SAFETY: it is as the interface says, apart from what must be refused.
    let error = unsafe { NativeModule::new_v2(library_of(vec![function], types)) }.err();
    assert_eq!(
        error.expect("it is refused"),
        "'f' has the iterator of a loop, which only that loop can have"
    );
}

#[test]
fn an_entry_of_a_loop_cannot_be_listed_with_objects() {
    let next = listed_function(
        &[value(kind::OBJECT_TO_CHANGE, 1)],
        &[value(kind::OBJECT, 0), value(kind::OBJECT, 0)],
        value(PAIR, 0),
        flag::NEXT,
        counted_call,
    );
    let iterator = v2::ObjectType {
        methods: List::new(keep_all(vec![next])),
        ..counted_type(b"Iterator", free_raw)
    };
    let types = vec![counted_type(b"End", free_raw), iterator];
    // SAFETY: as above.
    let error = unsafe { NativeModule::new_v2(library_of(Vec::new(), types)) }.err();
    let error = error.expect("it is refused");
    assert!(error.contains("gives the next entry of a loop"), "{error}");
}
