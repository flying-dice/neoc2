//! Loops over the objects of libraries, and objects that a function need not return.

use std::{
    ffi::c_void,
    ptr, slice,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use neoc_module::{
    Libraries, Methods, Object, ScriptObject,
    interface::{self, List, Payload, Returned, flag, kind, v2},
};

use super::{
    keep, keep_all, no_call,
    objects::{function_of, library_of, refused, type_of, value},
    shop::{Load, run, run_in, vm_with},
};
use crate::{Anything, Limits, NativeModule, tests::ALLOCATIONS_LEFT};

/// What one test has made and freed.
#[derive(Default)]
struct Counts {
    shelves: AtomicU32,
    shelves_freed: AtomicU32,
    iterators: AtomicU32,
    iterators_freed: AtomicU32,
    /// Shelves that were freed while an iterator was still over them.
    too_early: AtomicU32,
}

impl Counts {
    fn get(count: &AtomicU32) -> u32 {
        count.load(Ordering::Relaxed)
    }

    fn reset(&self) {
        for count in [
            &self.shelves,
            &self.shelves_freed,
            &self.iterators,
            &self.iterators_freed,
            &self.too_early,
        ] {
            count.store(0, Ordering::Relaxed);
        }
    }

    /// All that was made is freed, once, and in the right order.
    fn assert_all_freed(&self) {
        assert_eq!(Self::get(&self.shelves_freed), Self::get(&self.shelves));
        assert_eq!(Self::get(&self.iterators_freed), Self::get(&self.iterators));
        assert_eq!(Self::get(&self.too_early), 0);
    }
}

struct Shelf {
    fruit: Vec<String>,
    iterators: Arc<AtomicU32>,
    counts: &'static Counts,
}

impl Drop for Shelf {
    fn drop(&mut self) {
        if self.iterators.load(Ordering::Relaxed) > 0 {
            self.counts.too_early.fetch_add(1, Ordering::Relaxed);
        }
        self.counts.shelves_freed.fetch_add(1, Ordering::Relaxed);
    }
}

/// Its iterator points into the shelf, and reads it when it is dropped, so that Valgrind sees one that is dropped too late.
struct Fruits<'a> {
    shelf: &'a Shelf,
    rest: slice::Iter<'a, String>,
    /// Apart from the shelf, so that it can be counted down also then.
    live: Arc<AtomicU32>,
}

impl<'a> IntoIterator for &'a Shelf {
    type Item = &'a String;
    type IntoIter = Fruits<'a>;

    fn into_iter(self) -> Fruits<'a> {
        assert!(self.fruit.first().is_none_or(|it| it != "never"), "no loop");
        self.counts.iterators.fetch_add(1, Ordering::Relaxed);
        self.iterators.fetch_add(1, Ordering::Relaxed);
        Fruits {
            shelf: self,
            rest: self.fruit.iter(),
            live: self.iterators.clone(),
        }
    }
}

impl<'a> Iterator for Fruits<'a> {
    type Item = &'a String;

    fn next(&mut self) -> Option<&'a String> {
        let fruit = self.rest.next()?;
        assert!(fruit != "bad", "bad fruit");
        Some(fruit)
    }
}

impl Drop for Fruits<'_> {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::Relaxed);
        self.shelf
            .counts
            .iterators_freed
            .fetch_add(1, Ordering::Relaxed);
        let fragile = self.shelf.fruit.iter().any(|it| it == "fragile");
        assert!(!fragile, "the iterator broke");
    }
}

impl ScriptObject for Shelf {
    const NAME: &'static str = "Shelf";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .iterable(|fruit: &String| {
                assert!(fruit != "sour", "sour fruit");
                fruit.clone()
            })
            .add("put", Self::put)
            .add("count", Self::count)
            .add("close", close)
    }
}

impl Shelf {
    fn put(&mut self, fruit: &str) {
        self.fruit.push(fruit.to_owned());
    }

    fn count(&self) -> u32 {
        self.fruit.len() as u32
    }
}

fn close(_: Object<Shelf>) {}

fn read_and_change(_: &Shelf, _: &mut Shelf) {}

/// Its entries are objects, or an error for one that is sold.
struct Rack(Vec<String>);

struct Label(String);

impl ScriptObject for Label {
    const NAME: &'static str = "Label";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.add("text", |label: &Label| label.0.clone())
    }
}

impl<'a> IntoIterator for &'a Rack {
    type Item = &'a String;
    type IntoIter = slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl ScriptObject for Rack {
    const NAME: &'static str = "Rack";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .iterable(|name: &String| match &**name {
                "sold" => Err(Sold),
                name => Ok(Object::new(Label(name.to_owned()))),
            })
            .add("clear", |rack: &mut Rack| rack.0.clear())
    }
}

/// Its entries are integers, for which the VM needs types of its own.
struct Sizes(Vec<u64>);

impl<'a> IntoIterator for &'a Sizes {
    type Item = &'a u64;
    type IntoIter = slice::Iter<'a, u64>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl ScriptObject for Sizes {
    const NAME: &'static str = "Sizes";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.iterable(|size: &u64| *size)
    }
}

struct Sold;

impl std::fmt::Display for Sold {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("sold")
    }
}

impl neoc_module::ErrorCode for Sold {
    fn code(&self) -> &str {
        "sold"
    }
}

fn shelf_of(counts: &'static Counts, fruit: &str) -> Object<Shelf> {
    counts.shelves.fetch_add(1, Ordering::Relaxed);
    Object::new(Shelf {
        fruit: fruit.split_whitespace().map(str::to_owned).collect(),
        iterators: Arc::default(),
        counts,
    })
}

/// The library of one test, and what it has made and freed.
macro_rules! shelves {
    () => {{
        static COUNTS: OnceLock<Counts> = OnceLock::new();
        static MADE: OnceLock<Libraries> = OnceLock::new();
        let counts: &'static Counts = COUNTS.get_or_init(Counts::default);
        let libraries = *MADE.get_or_init(|| {
            neoc_module::Module::new()
                .function("open", |fruit: &str| {
                    shelf_of(COUNTS.get().expect("it was made with the library"), fruit)
                })
                .function("iterators", || {
                    let counts = COUNTS.get().expect("as above");
                    Counts::get(&counts.iterators) - Counts::get(&counts.iterators_freed)
                })
                .function("freed", || {
                    Counts::get(&COUNTS.get().expect("as above").shelves_freed)
                })
                .function("read_and_change", read_and_change)
                .function("rack_with_sold", || {
                    Object::new(Rack(vec!["pears".to_owned(), "sold".to_owned()]))
                })
                .function("rack", || {
                    Object::new(Rack(vec!["pears".to_owned(), "plums".to_owned()]))
                })
                .function("sizes", || Object::new(Sizes(vec![3, u64::MAX])))
                .into_libraries()
        });
        counts.reset();
        (libraries, counts)
    }};
}

/// At the start of each script.
const START: &str = r#"
    local function fails(part, call, ...)
        local ok, problem = pcall(call, ...)
        assert(not ok and string.find(tostring(problem), part, 1, true), tostring(problem))
    end
    local function all(object)
        local found = {}
        for entry in object do table.insert(found, tostring(entry)) end
        return table.concat(found, " ")
    end
"#;

fn run_shelves(libraries: Libraries, counts: &Counts, script: &str) {
    run(libraries, &[START, script].concat()).unwrap();
    counts.assert_all_freed();
}

#[test]
fn a_loop_gets_every_entry_in_order_and_the_object_can_be_read_meanwhile() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local shelf = native.open("a b c")
        assert(all(shelf) == "a b c")
        local found = {}
        for one in shelf do
            for other in shelf do table.insert(found, one .. other .. tostring(shelf:count())) end
        end
        assert(table.concat(found, " ") == "aa3 ab3 ac3 ba3 bb3 bc3 ca3 cb3 cc3")
        for _ in native.open("") do error("it is empty") end
        for fruit in shelf do break end
        assert(all(shelf) == "a b c")
        -- Neither is a method.
        assert(getmetatable(shelf).__index.__iter == nil and getmetatable(shelf).__index.__next == nil)
        "#,
    );
    assert_eq!(Counts::get(&counts.iterators), 8);
}

#[test]
fn entries_can_be_objects_and_integers() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local rack, labels = native.rack(), {}
        for label in rack do
            assert(typeof(label) == "Label")
            table.insert(labels, label)
        end
        rack:clear()
        assert(labels[1]:text() == "pears" and labels[2]:text() == "plums" and #labels == 2)
        local found = {}
        for size in native.sizes() do table.insert(found, `{size} {typeof(size)}`) end
        assert(table.concat(found, ", ") == "3 u64, 18446744073709551615 u64", table.concat(found, ", "))
        "#,
    );
}

#[test]
fn a_function_that_changes_or_takes_the_object_ends_its_loops() {
    fn forget(_: Anything) {}
    let (libraries, counts) = shelves!();
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.offer(c"forget", forget).unwrap();
    let script = r#"
        local shelf = native.open("a b")
        local ok, problem = pcall(function()
            for _ in shelf do
                shelf:put("c")
                -- The iterator is freed at once, not at the next step.
                assert(native.iterators() == 0)
            end
        end)
        assert(not ok and string.find(problem, ": 'put' ended this loop, because it can change the Shelf. Change it after the loop instead", 1, true), problem)
        assert(tostring(shelf:count()) == "3" and all(shelf) == "a b c")
        local steps = 0
        fails("'put' ended this loop", function()
            for _ in shelf do
                fails("'put' ended this loop", function() for _ in shelf do steps += 1 shelf:put("d") end end)
            end
        end)
        assert(steps == 1)
        fails("'close' ended this loop", function() for _ in shelf do shelf:close() end end)
        fails("invalid argument #1 to 'for' (the Shelf is gone, 'close' took it)", all, shelf)
        local other = native.open("a b")
        fails("'forget' ended this loop", function() for _ in other do forget(other) end end)
        fails("the Shelf is gone, 'forget' took it", all, other)
        local rack = native.rack()
        fails("'clear' ended this loop, because it can change the Rack", function() for _ in rack do rack:clear() end end)
        "#;
    run_in(&mut vm, &[START, script].concat()).unwrap();
    drop(vm);
    counts.assert_all_freed();
}

#[test]
fn a_call_that_fails_for_another_reason_still_ends_loops() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local shelf = native.open("a b")
        for _ in shelf do break end
        assert(native.iterators() == 1)
        fails("this call uses the Shelf already", native.read_and_change, shelf, shelf)
        assert(native.iterators() == 0)
        "#,
    );
}

#[test]
fn a_step_can_be_called_by_hand() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local shelf = native.open("a")
        local start = getmetatable(shelf).__iter
        fails("Shelf expected, got number", start, 3)
        fails("Shelf expected, got Rack", start, native.rack())
        local step = start(shelf)
        assert(step() == "a" and step() == nil and step() == nil)
        -- At the end the iterator is freed.
        assert(native.iterators() == 0)
        shelf:put("b")
        assert(step() == nil)
        local step = start(shelf)
        shelf:put("c")
        fails("'put' ended this loop", step)
        fails("'put' ended this loop", step)
        -- One that starts in a coroutine goes on elsewhere.
        local step = coroutine.wrap(function() return start(shelf) end)()
        assert(step() == "a" and step() == "b")
        "#,
    );
}

/// The loop alone must keep the object, and the iterator must be freed before it, whichever the collector takes first.
#[test]
fn the_collector_frees_an_iterator_before_its_object() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local steps = 0
        for _ in native.open("a b c") do
            for n = 1, 2000 do local _ = { n } end
            assert(native.freed() == 0)
            steps += 1
        end
        assert(steps == 3)
        for n = 1, 100 do
            for _ in native.open("a b") do break end
        end
        for _ = 1, 1000000 do
            if native.freed() > 50 then break end
            table.create(100)
        end
        assert(native.freed() > 50, native.freed())
        "#,
    );
    assert_eq!(Counts::get(&counts.shelves), 101);
}

#[test]
fn a_vm_can_end_in_the_middle_of_loops() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local shelf = native.open("a b")
        kept = getmetatable(shelf).__iter(shelf)
        kept()
        waits = coroutine.create(function()
            for _ in shelf do coroutine.yield() end
        end)
        coroutine.resume(waits)
        for _ in native.open("a b") do break end
        assert(native.iterators() == 3)
        "#,
    );
    assert_eq!(Counts::get(&counts.iterators), 3);
}

#[test]
fn a_limit_can_stop_a_script_in_the_middle_of_a_loop() {
    let (libraries, counts) = shelves!();
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.limit(Limits {
        time: Some(Duration::from_secs(1)),
        ..Limits::default()
    });
    let error = run_in(
        &mut vm,
        "local shelf = native.open('a') for _ in shelf do while true do end end",
    )
    .unwrap_err();
    assert!(error.contains("longer than its limit of 1s"), "{error}");
    drop(vm);
    assert_eq!(Counts::get(&counts.iterators), 1);
    counts.assert_all_freed();
}

#[test]
fn a_panic_of_the_library_in_a_loop_is_an_error() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        fails("for: no loop", all, native.open("never"))
        for _, fruit in { "bad", "sour" } do
            local shelf = native.open(`a {fruit} b`)
            local found = {}
            fails(`for: {fruit} fruit`, function() for one in shelf do table.insert(found, one) end end)
            assert(table.concat(found) == "a")
            shelf:put("c")
            assert(native.iterators() == 0)
        end
        -- What the iterator says when it is freed is only on stderr, wherever that happens.
        local fragile = native.open("fragile")
        assert(all(fragile) == "fragile")
        for _ in fragile do break end
        fragile:put("a")
        local step = getmetatable(fragile).__iter(fragile)
        assert(step() == "fragile")
        "#,
    );
}

#[test]
fn an_entry_that_fails_is_an_error_with_its_code() {
    let (libraries, counts) = shelves!();
    run_shelves(
        libraries,
        counts,
        r#"
        local rack, labels = native.rack_with_sold(), {}
        local ok, problem = pcall(function()
            for label in rack do table.insert(labels, label) end
        end)
        assert(not ok and problem.code == "sold" and problem.message == "sold")
        assert(#labels == 1 and labels[1]:text() == "pears")
        rack:clear()
        "#,
    );
}

/// Valgrind sees what leaks, and what is freed twice.
#[test]
fn a_loop_without_memory_frees_its_iterator() {
    let (libraries, counts) = shelves!();
    let mut vm = vm_with(vec![("native", Load::V2(libraries.v2))]);
    vm.offer(c"refuse_after", |allocations: u32| {
        ALLOCATIONS_LEFT.set(Some(allocations));
    })
    .unwrap();
    vm.offer(c"refuse_no_more", || ALLOCATIONS_LEFT.set(None))
        .unwrap();
    // Luau asks for memory for many small values at once, so this keeps all that it makes.
    run_in(
        &mut vm,
        r#"
        local shelf = native.open("a")
        local start = getmetatable(shelf).__iter
        local kept, refused = {}, 0
        for n = 1, 8000 do
            refuse_after(n % 4)
            local ok, result = pcall(start, shelf)
            refuse_no_more()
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
    drop(vm);
    assert!(Counts::get(&counts.iterators) > 1000);
    counts.assert_all_freed();
}

#[test]
fn an_object_need_not_be_there() {
    static FREED: AtomicU32 = AtomicU32::new(0);
    struct Pear;
    impl Drop for Pear {
        fn drop(&mut self) {
            FREED.fetch_add(1, Ordering::Relaxed);
        }
    }
    impl ScriptObject for Pear {
        const NAME: &'static str = "Pear";
    }
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        neoc_module::Module::new()
            .function("find", |there: bool| there.then(|| Object::new(Pear)))
            .function("buy", |there: u8| match there {
                0 => Ok(None),
                1 => Ok(Some(Object::new(Pear))),
                _ => Err(Sold),
            })
            .into_libraries()
    });
    run(
        libraries,
        r##"
        assert(typeof(native.find(true)) == "Pear" and typeof(native.buy(1)) == "Pear")
        for _, call in { { native.find, false }, { native.buy, 0 } } do
            assert(select("#", call[1](call[2])) == 1 and call[1](call[2]) == nil)
        end
        local ok, problem = pcall(native.buy, 2)
        assert(not ok and problem.code == "sold", tostring(problem))
        "##,
    )
    .unwrap();
    assert_eq!(FREED.load(Ordering::Relaxed), 2);
}

mod embedded {
    /// Of this program, with the name of the type of the library.
    pub struct Shelf;
}

#[test]
fn an_object_with_the_same_type_name_is_refused_with_the_reason() {
    let (libraries, counts) = shelves!();
    let mut vm = vm_with(vec![
        ("native", Load::V2(libraries.v2)),
        ("other", Load::V2(libraries.v2)),
    ]);
    vm.offer(c"ours", || crate::Object::new(embedded::Shelf))
        .unwrap();
    vm.offer(c"take_ours", |_: &embedded::Shelf| ()).unwrap();
    let script = r#"
        local reason = "(this Shelf is of another module, which has a type of its own. Convert it by its value)"
        -- From this program to the library, and from the library to this program.
        fails("invalid argument #1 to 'read_and_change' " .. reason, native.read_and_change, ours(), native.open(""))
        fails("invalid argument #1 to 'take_ours' " .. reason, take_ours, native.open(""))
        "#;
    run_in(&mut vm, &[START, script].concat()).unwrap();
    drop(vm);
    counts.assert_all_freed();
}

/// The methods of Lute's durations have no name of their own for the error.
#[test]
fn a_function_without_a_name_refuses_an_object_with_the_same_type_name_too() {
    struct Span;
    impl ScriptObject for Span {
        const NAME: &'static str = "duration";
    }
    static LIBRARIES: OnceLock<Libraries> = OnceLock::new();
    let libraries = *LIBRARIES.get_or_init(|| {
        neoc_module::Module::new()
            .function("open", || Object::new(Span))
            .into_libraries()
    });
    run(
        libraries,
        r#"
        local second = require("@lute/time").seconds(1)
        local ok, problem = pcall(second.toSeconds, native.open())
        assert(not ok and string.find(problem, "(this duration is of another module", 1, true), problem)
        "#,
    )
    .unwrap();
}

#[test]
fn the_v1_part_of_a_library_with_a_loop_or_an_optional_object_is_refused() {
    static LOOPS: OnceLock<Libraries> = OnceLock::new();
    static OPTIONAL: OnceLock<Libraries> = OnceLock::new();
    let loops = *LOOPS.get_or_init(|| {
        neoc_module::Module::new()
            .function("open", || Object::new(Rack(Vec::new())))
            .into_libraries()
    });
    let optional = *OPTIONAL.get_or_init(|| {
        neoc_module::Module::new()
            .function("open", || None::<Object<Rack>>)
            .into_libraries()
    });
    for (library, result) in [(loops, kind::OBJECT), (optional, kind::OPTIONAL_OBJECT)] {
        // SAFETY: just made, and never freed.
        let [open] = (unsafe { library.v1.functions.items() }) else {
            panic!("one function");
        };
        assert_eq!(open.result, result);
        let mut vm = vm_with(vec![("native", Load::V1(library.v1))]);
        let error = run_in(&mut vm, "").unwrap_err();
        assert!(
            error.ends_with("'open' needs a newer version of neoc"),
            "{error}"
        );
    }
}

#[test]
fn the_flags_and_the_kind_of_v2_are_refused_in_v1() {
    for (result, flags) in [
        (kind::NOTHING, flag::STARTS_LOOP),
        (kind::NOTHING, flag::NEXT),
        (kind::OPTIONAL_OBJECT, 0),
    ] {
        let function = interface::Function {
            name: List::new(b"f"),
            parameters: List::new(&[]),
            result,
            flags,
            call: no_call,
        };
        let module = keep(interface::Module {
            name: List::new(b""),
            functions: List::new(keep_all(vec![function])),
            modules: List::new(&[]),
        });
        // SAFETY: it is as the interface says, apart from what must be refused.
        let error = unsafe { NativeModule::new(module) }.err();
        assert_eq!(error.unwrap(), "'f' needs a newer version of neoc");
    }
}

// The types of the hand-built libraries.
const SHELF: u32 = 0;
const ITERATOR: u32 = 1;

fn method(parameters: &[v2::Value], result: v2::Value, flags: u32) -> v2::Function {
    function_of(keep_all(parameters.to_vec()), result, flags, no_call)
}

fn starts() -> v2::Function {
    let shelf = value(kind::OBJECT, SHELF);
    method(&[shelf], value(kind::OBJECT, ITERATOR), flag::STARTS_LOOP)
}

fn next() -> v2::Function {
    let iterator = value(kind::OBJECT_TO_CHANGE, ITERATOR);
    method(&[iterator], value(kind::F64, 0), flag::NEXT)
}

/// A library with these functions, and a `Shelf` and its iterator with these methods.
fn library(
    functions: Vec<v2::Function>,
    shelf: Vec<v2::Function>,
    iterator: Vec<v2::Function>,
) -> &'static v2::Library {
    let types = vec![
        type_of(b"Shelf", keep_all(shelf), 0),
        type_of(b"Iterator", keep_all(iterator), 0),
    ];
    library_of(functions, types)
}

fn assert_loads(library: &'static v2::Library) {
    // SAFETY: it is as the interface says.
    let error = unsafe { NativeModule::new_v2(library) }.err();
    assert_eq!(error, None);
}

#[test]
fn only_methods_can_have_the_flags_of_a_loop() {
    assert_loads(library(Vec::new(), vec![starts()], vec![next()]));
    let none = value(kind::NOTHING, 0);
    for flags in [flag::STARTS_LOOP, flag::NEXT] {
        let function = method(&[], none, flags);
        assert_eq!(
            refused(library(vec![function], Vec::new(), Vec::new())),
            "'f' is not a method, so it can neither start a loop nor give its next entry"
        );
    }
}

#[test]
fn no_other_flag_goes_with_one_of_a_loop() {
    let shelf = value(kind::OBJECT, SHELF);
    let none = value(kind::NOTHING, 0);
    // A flag that has no meaning yet.
    let unknown = 32;
    for of_loop in [flag::STARTS_LOOP, flag::NEXT] {
        let other_of_loop = (flag::STARTS_LOOP | flag::NEXT) & !of_loop;
        for (other, problem) in [
            (flag::FROM_NEOC, "needs a newer version of neoc"),
            (flag::ON_THREAD, "has flags that do not go together"),
            (
                flag::ON_THREAD | flag::CAN_ASK,
                "has flags that do not go together",
            ),
            (flag::CAN_ASK, "needs a newer version of neoc"),
            (other_of_loop, "has flags that do not go together"),
            (unknown, "needs a newer version of neoc"),
        ] {
            let method = method(&[shelf], none, of_loop | other);
            assert_eq!(
                refused(library(Vec::new(), vec![method], Vec::new())),
                format!("'f' {problem}"),
                "{of_loop} with {other}"
            );
        }
    }
}

#[test]
fn what_starts_a_loop_reads_its_object_and_returns_an_iterator() {
    let shelf = value(kind::OBJECT, SHELF);
    let iterator = value(kind::OBJECT, ITERATOR);
    let number = value(kind::F64, 0);
    for (parameters, result) in [
        (&[shelf, number][..], iterator),
        (&[value(kind::OBJECT_TO_CHANGE, SHELF)], iterator),
        (&[value(kind::OBJECT_TO_TAKE, SHELF)], iterator),
        (&[shelf], value(kind::NOTHING, 0)),
        (&[shelf], number),
        (&[shelf], shelf),
        (&[shelf], value(kind::OPTIONAL_OBJECT, ITERATOR)),
    ] {
        let start = method(parameters, result, flag::STARTS_LOOP);
        assert_eq!(
            refused(library(Vec::new(), vec![start], vec![next()])),
            "the method 'f' of 'Shelf' starts a loop, so it must take only its object, to read it, and return an iterator"
        );
    }
    assert_eq!(
        refused(library(Vec::new(), vec![starts(), starts()], vec![next()])),
        "the method 'f' of 'Shelf' starts a loop, which another method of its type does already"
    );
}

#[test]
fn an_iterator_has_one_method_which_changes_it_and_gives_what_is_there() {
    let iterator = value(kind::OBJECT_TO_CHANGE, ITERATOR);
    let number = value(kind::F64, 0);
    let refuses = |methods: Vec<v2::Function>, problem: &str| {
        assert_eq!(
            refused(library(Vec::new(), Vec::new(), methods)),
            format!("the method 'f' of 'Iterator' {problem}")
        );
    };
    let other = || method(&[iterator], number, 0);
    for methods in [
        vec![next(), other()],
        vec![other(), next()],
        vec![next(), next()],
    ] {
        refuses(
            methods,
            "gives the next entry of a loop, so it must be the only method of its type",
        );
    }
    for parameters in [
        &[value(kind::OBJECT, ITERATOR)][..],
        &[value(kind::OBJECT_TO_TAKE, ITERATOR)],
        &[iterator, number],
    ] {
        refuses(
            vec![method(parameters, number, flag::NEXT)],
            "gives the next entry of a loop, so it must take only its object, to change it",
        );
    }
    for result in [
        value(kind::NOTHING, 0),
        value(kind::DATA, 0),
        value(kind::OPTIONAL_OBJECT, SHELF),
        value(kind::OPTIONAL_ITEM, 0),
        value(kind::OPTIONAL_U64, 0),
        value(kind::OPTIONAL_I64, 0),
        value(kind::several(&[kind::OPTIONAL_ITEM, kind::ITEM], false), 0),
        value(kind::several(&[kind::OPTIONAL_U64, kind::F64], false), 0),
        value(kind::several(&[kind::DATA, kind::F64], false), 0),
        value(kind::several(&[kind::F64, kind::BOOL], true), 0),
    ] {
        refuses(
            vec![method(&[iterator], result, flag::NEXT)],
            "gives the next entry of a loop, so its result must be 3 values at most, and the first cannot be `nil`",
        );
    }
    for result in [
        value(kind::F64, 0),
        value(kind::OBJECT, SHELF),
        value(kind::ITEM, 0),
        value(kind::several(&[kind::ITEM, kind::OPTIONAL_ITEM], false), 0),
        value(
            kind::several(&[kind::F64, kind::OPTIONAL_U64, kind::DATA], false),
            0,
        ),
    ] {
        let next = method(&[iterator], result, flag::NEXT);
        assert_loads(library(Vec::new(), Vec::new(), vec![next]));
    }
}

#[test]
fn an_iterator_is_only_for_its_loop() {
    let problem = "'f' has the iterator of a loop, which only that loop can have";
    let none = value(kind::NOTHING, 0);
    let shelf = value(kind::OBJECT, SHELF);
    for (parameters, result) in [
        (&[value(kind::OBJECT, ITERATOR)][..], none),
        (&[value(kind::OBJECT_TO_CHANGE, ITERATOR)], none),
        (&[value(kind::OBJECT_TO_TAKE, ITERATOR)], none),
        (&[], value(kind::OBJECT, ITERATOR)),
        (&[], value(kind::OPTIONAL_OBJECT, ITERATOR)),
    ] {
        let function = method(parameters, result, 0);
        assert_eq!(
            refused(library(vec![function], Vec::new(), vec![next()])),
            problem
        );
    }
    let takes = method(&[shelf, value(kind::OBJECT, ITERATOR)], none, 0);
    let returns = method(&[shelf], value(kind::OBJECT, ITERATOR), 0);
    for other in [takes, returns] {
        assert_eq!(
            refused(library(Vec::new(), vec![other], vec![next()])),
            problem
        );
    }
    // Not even as an entry of another loop, or of its own.
    let iterator = value(kind::OBJECT_TO_CHANGE, ITERATOR);
    let gives_itself = method(&[iterator], value(kind::OBJECT, ITERATOR), flag::NEXT);
    assert_eq!(
        refused(library(Vec::new(), Vec::new(), vec![gives_itself])),
        problem
    );
}

#[test]
fn an_optional_object_is_only_a_result_of_a_type_on_the_thread_of_the_script() {
    let none = value(kind::NOTHING, 0);
    let optional = value(kind::OPTIONAL_OBJECT, SHELF);
    let with = |parameters: &[v2::Value], result, flags| {
        let function = method(parameters, result, flags);
        refused(library(vec![function], Vec::new(), Vec::new()))
    };
    assert_eq!(
        with(&[optional], none, 0),
        "'f' needs a newer version of neoc"
    );
    // Numbers that have no meaning here.
    for unknown in [31, 32] {
        assert_eq!(
            with(&[], value(unknown, 0), 0),
            "'f' needs a newer version of neoc"
        );
    }
    assert_eq!(
        with(&[], value(kind::OPTIONAL_OBJECT, 2), 0),
        "'f' has an object of a type that its module does not have"
    );
    assert_eq!(
        with(&[], optional, flag::ON_THREAD),
        "'f' is to run on another thread with an object, but objects stay on the thread of the script"
    );
}

/// How often the objects of the hand-built libraries below were freed.
static HAND_SHELVES_FREED: AtomicU32 = AtomicU32::new(0);
static HAND_ITERATORS_FREED: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn count_shelf(_: *mut c_void) {
    HAND_SHELVES_FREED.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn count_iterator(_: *mut c_void) {
    HAND_ITERATORS_FREED.fetch_add(1, Ordering::Relaxed);
}

/// A call that returns this kind, with an object if it is one. Nothing reads what the pointer leads to.
unsafe extern "C" fn gives<const KIND: u32, const THERE: bool>(
    _: *const Payload,
    result: *mut Returned,
) {
    let object = if THERE {
        ptr::dangling_mut::<u64>().cast()
    } else {
        ptr::null_mut()
    };
    let payload = if KIND == kind::PANIC {
        Payload {
            text: List::new(b"a bug"),
        }
    } else {
        Payload { object }
    };
    // SAFETY: `neoc` passes a place for the result.
    unsafe {
        (*result).kind = KIND;
        (*result).payload = payload;
    }
}

#[test]
fn what_the_methods_of_a_loop_return_is_checked() {
    let shelf = value(kind::OBJECT, SHELF);
    let iterator = value(kind::OBJECT, ITERATOR);
    let to_change = value(kind::OBJECT_TO_CHANGE, ITERATOR);
    let bad = "'for' did not return what its module says";
    let good: interface::Call = gives::<{ kind::OBJECT }, true>;
    let number: interface::Call = gives::<{ kind::BOOL }, false>;
    for (start, next, problem) in [
        (
            gives::<{ kind::OBJECT }, false> as interface::Call,
            number,
            bad,
        ),
        (gives::<{ kind::OPTIONAL_OBJECT }, true>, number, bad),
        (gives::<{ kind::NOTHING }, false>, number, bad),
        (gives::<{ kind::PANIC }, false>, number, "for: a bug"),
        (good, number, bad),
        (good, gives::<{ kind::PANIC }, false>, "for: a bug"),
    ] {
        let start = function_of(keep_all(vec![shelf]), iterator, flag::STARTS_LOOP, start);
        let next = function_of(
            keep_all(vec![to_change]),
            value(kind::F64, 0),
            flag::NEXT,
            next,
        );
        let types = [
            (&b"Shelf"[..], start, count_shelf as unsafe extern "C" fn(_)),
            (b"Iterator", next, count_iterator),
        ];
        let types = types.map(|(name, method, free)| v2::ObjectType {
            name: List::new(name),
            methods: List::new(keep_all(vec![method])),
            flags: 0,
            free,
        });
        let open = function_of(&[], shelf, 0, good);
        let library = library_of(vec![open], types.into());
        HAND_SHELVES_FREED.store(0, Ordering::Relaxed);
        HAND_ITERATORS_FREED.store(0, Ordering::Relaxed);
        let mut vm = vm_with(vec![("native", Load::V2(library))]);
        let error = run_in(&mut vm, "for _ in native.f() do end").unwrap_err();
        assert!(error.ends_with(problem), "{error}");
        drop(vm);
        assert_eq!(HAND_SHELVES_FREED.load(Ordering::Relaxed), 1);
        let started = u32::from(start_has_worked(library));
        assert_eq!(HAND_ITERATORS_FREED.load(Ordering::Relaxed), started);
    }
}

/// An entry that is an item cannot be `nil`, also if the data says so.
#[test]
fn an_item_of_nothing_is_no_entry() {
    static NOTHING: u64 = 0;
    unsafe extern "C" fn nothing_item(_: *const Payload, result: *mut Returned) {
        // SAFETY: `neoc` passes a place for the result, and what it leads to is kept.
        unsafe {
            let data = keep_all(vec![interface::Data {
                kind: kind::NOTHING,
                payload: Payload { unsigned: NOTHING },
            }]);
            (*result).kind = kind::ITEM;
            (*result).payload.data = data.as_ptr();
        }
    }
    let shelf = value(kind::OBJECT, SHELF);
    let iterator = value(kind::OBJECT, ITERATOR);
    let to_change = value(kind::OBJECT_TO_CHANGE, ITERATOR);
    let good: interface::Call = gives::<{ kind::OBJECT }, true>;
    let start = function_of(keep_all(vec![shelf]), iterator, flag::STARTS_LOOP, good);
    let next = function_of(
        keep_all(vec![to_change]),
        value(kind::ITEM, 0),
        flag::NEXT,
        nothing_item,
    );
    let types = vec![
        type_of(b"Shelf", keep_all(vec![start]), 0),
        type_of(b"Iterator", keep_all(vec![next]), 0),
    ];
    // Their `free` must not do anything, as the objects lead nowhere.
    let types = types
        .into_iter()
        .map(|of| v2::ObjectType {
            free: forget_object,
            ..of
        })
        .collect();
    let open = function_of(&[], shelf, 0, good);
    let library = library_of(vec![open], types);
    let mut vm = vm_with(vec![("native", Load::V2(library))]);
    let error = run_in(&mut vm, "for _ in native.f() do end").unwrap_err();
    assert!(
        error.ends_with("'for' did not return what its module says"),
        "{error}"
    );
}

unsafe extern "C" fn forget_object(_: *mut c_void) {}

/// Whether the method that starts a loop returns an iterator.
fn start_has_worked(library: &'static v2::Library) -> bool {
    let mut returned = Returned {
        kind: kind::NOTHING,
        payload: Payload { unsigned: 0 },
        free: None,
        owner: ptr::null_mut(),
    };
    // SAFETY: it is as above, and reads no argument.
    unsafe {
        let start = &library.types.items()[0].methods.items()[0];
        (start.call)(ptr::null(), &mut returned);
        returned.kind == kind::OBJECT && !returned.payload.object.is_null()
    }
}
