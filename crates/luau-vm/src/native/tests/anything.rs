//! Functions of libraries that take any value, as the linked `Anything` does: what becomes of objects.
//!
//! The types that count here have no size, so that a value that is forgotten leaks no memory, which Valgrind would take for a mistake.

use std::{cell::Cell, ops::Range, ptr, sync::OnceLock};

use neoc_module::{
    Libraries, Methods, Object, ScriptObject,
    interface::{self, List, Payload, Returned, flag, kind, v2},
};

use super::{
    keep, module_of,
    objects::{function_of, library_of, refused, type_of, value},
    shop::{Load, run_in, vm_with},
};
use crate::{Anything, NativeModule, Vm};

thread_local! {
    /// How often this thread has dropped a `Stone` of a library, or a `Fragile`.
    static STONES: Cell<u32> = const { Cell::new(0) };
    /// How often it has dropped a `Pebble`, which this program has.
    static PEBBLES: Cell<u32> = const { Cell::new(0) };
}

struct Stone;

impl Drop for Stone {
    fn drop(&mut self) {
        STONES.set(STONES.get() + 1);
    }
}

impl ScriptObject for Stone {
    const NAME: &'static str = "Stone";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods
            .add("look", Self::look)
            .add("swallow", Self::swallow)
    }
}

impl Stone {
    fn look(&self) {}

    fn swallow(&self, _: neoc_module::Anything) {}
}

struct Fragile;

impl Drop for Fragile {
    fn drop(&mut self) {
        STONES.set(STONES.get() + 1);
        panic!("it broke");
    }
}

impl ScriptObject for Fragile {
    const NAME: &'static str = "Fragile";
}

struct Pebble;

impl Drop for Pebble {
    fn drop(&mut self) {
        PEBBLES.set(PEBBLES.get() + 1);
    }
}

/// Without a size too, as one of them is forgotten.
struct Bag;

impl IntoIterator for &Bag {
    type Item = u32;
    type IntoIter = Range<u32>;

    fn into_iter(self) -> Self::IntoIter {
        0..2
    }
}

impl ScriptObject for Bag {
    const NAME: &'static str = "Bag";

    fn methods(methods: Methods<Self>) -> Methods<Self> {
        methods.iterable(|number: u32| number)
    }
}

fn take(_: neoc_module::Anything) {}

fn forget(value: neoc_module::Anything) {
    std::mem::forget(value);
}

fn crash(_: neoc_module::Anything) {
    panic!("a bug");
}

fn take_both(_: neoc_module::Anything, _: neoc_module::Anything) {}
fn take_and_look(_: neoc_module::Anything, _: &Stone) {}
fn look_and_take(_: &Stone, _: neoc_module::Anything) {}
fn take_and_change(_: neoc_module::Anything, _: &mut Stone) {}
fn change_and_take(_: &mut Stone, _: neoc_module::Anything) {}
fn take_with_a_number(_: neoc_module::Anything, _: u32) {}

fn library() -> Libraries {
    neoc_module::Module::new()
        .function("open", || Object::new(Stone))
        .function("fragile", || Object::new(Fragile))
        .function("bag", || Object::new(Bag))
        .function("seeds", || u64::MAX)
        .function("take", take)
        .function("forget", forget)
        .function("crash", crash)
        .function("take_both", take_both)
        .function("take_and_look", take_and_look)
        .function("look_and_take", look_and_take)
        .function("take_and_change", take_and_change)
        .function("change_and_take", change_and_take)
        .function("take_with_a_number", take_with_a_number)
        .into_libraries()
}

/// Two libraries with the same functions, each of which has its own types.
fn libraries() -> [Libraries; 2] {
    static LIBRARIES: OnceLock<[Libraries; 2]> = OnceLock::new();
    *LIBRARIES.get_or_init(|| [library(), library()])
}

/// With `native` and `other`, and with what this program has: `pebble`, and `linked_take`.
fn vm() -> Vm {
    let [native, other] = libraries();
    let mut vm = vm_with(vec![
        ("native", Load::V2(native.v2)),
        ("other", Load::V2(other.v2)),
    ]);
    vm.offer(c"pebble", || crate::Object::new(Pebble)).unwrap();
    vm.offer(c"linked_take", |_: Anything| {}).unwrap();
    vm
}

/// Before each script.
const START: &str = r#"
local other = require('./other')
local function fails(words, call, ...)
    local ok, problem = pcall(call, ...)
    assert(not ok and string.find(problem, words, 1, true), problem)
end
"#;

fn run(script: &str) -> Vm {
    STONES.set(0);
    PEBBLES.set(0);
    let mut vm = vm();
    run_in(&mut vm, &[START, script].concat()).unwrap();
    vm
}

/// Ends the VM, and says how often stones and pebbles were dropped by then.
fn dropped(vm: Vm) -> (u32, u32) {
    drop(vm);
    (STONES.get(), PEBBLES.get())
}

#[test]
fn any_value_passes_as_into_the_linked_one_and_stays_as_it_is() {
    let vm = run(r##"
        local kept = { "pear", inner = {} }
        local waiting = coroutine.create(function() return 1 end)
        local inner = kept.inner
        local values = {
            1, 0 / 0, "pear", "\xff\0", true, false, native.seeds(), kept, print, waiting, vector.create(1, 2, 3), buffer.create(1),
        }
        for _, call in { linked_take, native.take, native.forget } do
            for place = 1, #values do
                assert(select("#", call(values[place])) == 0)
            end
            assert(select("#", call(nil)) == 0)
            -- Only the first argument counts.
            assert(select("#", call(1, 2)) == 0)
        end
        assert(kept[1] == "pear" and kept.inner == inner and next(inner) == nil)
        assert(coroutine.status(waiting) == "suspended" and select(2, coroutine.resume(waiting)) == 1)
        -- The same words for a missing one.
        local _, linked = pcall(linked_take)
        local _, ours = pcall(native.take)
        assert(linked == "missing argument #1" and ours == linked, `{linked}; {ours}`)
        fails("missing argument #2", native.take_both, native.open())
        "##);
    assert_eq!(dropped(vm), (1, 0));
}

#[test]
fn an_object_of_any_sort_is_gone_and_freed_once() {
    let vm = run(r#"
        local own, theirs, linked = native.open(), other.open(), pebble()
        native.take(own)
        fails("the Stone is gone, 'take' took it", own.look, own)
        fails("the Stone is gone, 'take' took it", native.take, own)
        fails("the Stone is gone, 'take' took it", linked_take, own)
        native.take(theirs)
        fails("the Stone is gone, 'take' took it", theirs.look, theirs)
        native.take(linked)
        fails("the Pebble is gone, 'take' took it", native.take, linked)
        fails("the Pebble is gone, 'take' took it", linked_take, linked)
        "#);
    assert_eq!((STONES.get(), PEBBLES.get()), (2, 1));
    assert_eq!(dropped(vm), (2, 1));
}

#[test]
fn a_method_takes_any_value_too() {
    let vm = run(r#"
        local stone, swallowed = native.open(), native.open()
        stone:swallow(swallowed)
        stone:swallow(1)
        fails("the Stone is gone, 'swallow' took it", swallowed.look, swallowed)
        fails("this call uses the Stone already", stone.swallow, stone, stone)
        stone:look()
        "#);
    assert_eq!(STONES.get(), 1);
    assert_eq!(dropped(vm), (2, 0));
}

#[test]
fn a_value_that_the_library_forgets_is_never_freed() {
    let vm = run(r#"
        local own, theirs, linked = native.open(), other.open(), pebble()
        for _, object in { own, theirs, linked } do
            native.forget(object)
            fails("is gone, 'forget' took it", native.take, object)
        end
        for _ = 1, 100000 do table.create(100) end
        "#);
    assert_eq!(dropped(vm), (0, 0));
}

#[test]
fn a_panic_in_the_function_frees_what_it_has_taken() {
    let vm = run(r#"
        local own, linked = native.open(), pebble()
        fails("crash: a bug", native.crash, own)
        fails("crash: a bug", native.crash, linked)
        fails("the Stone is gone, 'crash' took it", own.look, own)
        "#);
    assert_eq!((STONES.get(), PEBBLES.get()), (1, 1));
    assert_eq!(dropped(vm), (1, 1));
}

/// A linked function raises it instead.
#[test]
fn a_panic_of_a_destructor_does_not_reach_the_script() {
    let vm = run("native.take(native.fragile())");
    assert_eq!(STONES.get(), 1);
    assert_eq!(dropped(vm), (1, 0));
}

#[test]
fn one_call_cannot_use_an_object_that_it_takes_elsewhere() {
    let vm = run(r#"
        local own = native.open()
        for _, call in {
            native.take_both, native.take_and_look, native.look_and_take, native.take_and_change, native.change_and_take,
        } do
            fails("invalid argument #2", call, own, own)
            fails("this call uses the Stone already", call, own, own)
        end
        local linked = pebble()
        fails("this call uses the Pebble already", native.take_both, linked, linked)
        own:look()
        "#);
    assert_eq!((STONES.get(), PEBBLES.get()), (0, 0));
    assert_eq!(dropped(vm), (1, 1));
}

#[test]
fn a_wrong_argument_beside_it_frees_nothing() {
    let vm = run(r#"
        local own, linked, gone = native.open(), pebble(), native.open()
        native.take(gone)
        for _, object in { own, linked } do
            fails("invalid argument #2 to 'take_with_a_number'", native.take_with_a_number, object, -1)
            fails("missing argument #2 to 'take_with_a_number'", native.take_with_a_number, object)
            fails("the Stone is gone, 'take' took it", native.take_both, object, gone)
            fails("invalid argument #2 to 'take_and_look'", native.take_and_look, object, 5)
            fails("invalid argument #2 to 'take_and_look'", native.take_and_look, object, other.open())
            native.take_with_a_number(1, 1)
        end
        own:look()
        -- Both are still there to take.
        native.take_both(own, linked)
        "#);
    assert_eq!(dropped(vm), (4, 1));
}

#[test]
fn a_running_loop_over_the_object_ends() {
    let vm = run(r#"
        for _, call in { native.take, native.forget } do
            local bag, steps = native.bag(), 0
            local ok, problem = pcall(function()
                for _ in bag do
                    steps += 1
                    call(bag)
                end
            end)
            assert(not ok and steps == 1 and string.find(problem, "ended this loop, because it can change the Bag", 1, true), problem)
        end
        "#);
    drop(vm);
}

#[test]
fn two_vms_are_apart() {
    let one = run("kept = native.open() native.take(native.open())");
    let mut other = vm();
    run_in(
        &mut other,
        "local kept = native.open() native.take(kept) local next = native.open() next:look()",
    )
    .unwrap();
    assert_eq!(STONES.get(), 2);
    drop(other);
    assert_eq!(STONES.get(), 3);
    assert_eq!(dropped(one), (4, 0));
}

#[test]
fn what_cannot_be_any_value_is_refused() {
    let none = value(kind::NOTHING, 0);
    let anything = value(kind::ANYTHING, 0);
    let newer = "'f' needs a newer version of neoc";
    let with = |function| library_of(vec![function], vec![type_of(b"Shelf", &[], 0)]);

    unsafe extern "C" fn never(_: *const Payload, _: *mut Returned) {
        unreachable!("it is not loaded")
    }
    // As a result, alone and as one of several, and with a type.
    let several = kind::several(&[kind::TEXT, kind::ANYTHING], false);
    for result in [anything, value(several, 0)] {
        assert_eq!(refused(with(function_of(&[], result, 0, never))), newer);
    }
    let typed: &[v2::Value] = keep([value(kind::ANYTHING, 1)]);
    assert_eq!(refused(with(function_of(typed, none, 0, never))), newer);
    let listed = kind::several(&[kind::F64; 4], false);
    let behind: &[v2::Value] = keep([
        value(kind::F64, 0),
        value(kind::F64, 0),
        value(kind::F64, 0),
        anything,
    ]);
    let mut function = function_of(&[], value(listed, 0), 0, never);
    function.parameters = List {
        first: behind.as_ptr(),
        count: 0,
    };
    assert_eq!(refused(with(function)), newer);

    let parameters: &[v2::Value] = keep([anything]);
    assert_eq!(
        refused(with(function_of(parameters, none, flag::ON_THREAD, never))),
        "'f' is to run on another thread with an object, but objects stay on the thread of the script"
    );

    // As the object of a method, but not behind it.
    let methods: &[v2::Function] = keep([function_of(parameters, none, 0, never)]);
    let library = library_of(Vec::new(), vec![type_of(b"Shelf", methods, 0)]);
    assert_eq!(
        refused(library),
        "the method 'f' of 'Shelf' does not take its object first"
    );
    let behind_it: &[v2::Value] = keep([value(kind::OBJECT, 0), anything]);
    let methods: &[v2::Function] = keep([function_of(behind_it, none, 0, never)]);
    let library = library_of(Vec::new(), vec![type_of(b"Shelf", methods, 0)]);
    // SAFETY: it is as the interface says.
    assert!(unsafe { NativeModule::new_v2(library) }.is_ok());

    // The first interface has no objects.
    let functions = keep([interface::Function {
        name: List::new(b"f"),
        parameters: List::new(keep([kind::ANYTHING])),
        result: kind::NOTHING,
        flags: 0,
        call: never,
    }]);
    // SAFETY: it is as the interface says, apart from what must be refused.
    let loaded = unsafe { NativeModule::new(module_of(functions)) };
    assert_eq!(loaded.err().expect("it is refused"), newer);
}

thread_local! {
    /// Whether each argument of `ignore` was an object.
    static WERE_OBJECTS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

#[test]
fn a_library_that_never_writes_the_mark_frees_nothing() {
    /// As a library in C could: it looks, and does nothing.
    unsafe extern "C" fn ignore(arguments: *const Payload, result: *mut Returned) {
        // SAFETY: `neoc` passes one argument of the kind `ANYTHING`, and room for the result.
        unsafe {
            let is_dropped = (*arguments).is_dropped;
            let (objects, others) = WERE_OBJECTS.get();
            WERE_OBJECTS.set(if is_dropped.is_null() {
                (objects, others + 1)
            } else {
                assert_eq!(*is_dropped, 0);
                (objects + 1, others)
            });
            result.write(Returned {
                kind: kind::NOTHING,
                payload: Payload { unsigned: 0 },
                free: None,
                owner: ptr::null_mut(),
            });
        }
    }
    let parameters: &[v2::Value] = keep([value(kind::ANYTHING, 0)]);
    // Without any type, too.
    let library = library_of(
        vec![function_of(parameters, value(kind::NOTHING, 0), 0, ignore)],
        Vec::new(),
    );
    STONES.set(0);
    PEBBLES.set(0);
    let [native, _] = libraries();
    let mut vm = vm_with(vec![
        ("native", Load::V2(library)),
        ("other", Load::V2(native.v2)),
    ]);
    vm.offer(c"pebble", || crate::Object::new(Pebble)).unwrap();
    run_in(
        &mut vm,
        r#"
        local stone, linked = require('./other').open(), pebble()
        native.f(1)
        native.f({})
        native.f(stone)
        native.f(linked)
        assert(not pcall(native.f, stone))
        "#,
    )
    .unwrap();
    assert_eq!(WERE_OBJECTS.get(), (2, 2));
    assert_eq!(dropped(vm), (0, 0));
}
